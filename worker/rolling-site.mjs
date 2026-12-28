import {activeRelease, directAsset, releaseId} from "./release-state.mjs";

const artifacts = new Map([
  ["/cloudflare-data.mjs", "cloudflare-data.mjs"],
  ["/archive/", "archive.html"],
]);

export default {
  async fetch(request, env) {
    const path = new URL(request.url).pathname;
    const artifact = artifacts.get(path);
    if (!["GET", "HEAD"].includes(request.method) || (!artifact && !directAsset.test(path))) {
      return env.ASSETS.fetch(request);
    }
    const active = await activeRelease(env.DATA);
    if (!active) return env.ASSETS.fetch(request);
    const version = artifact ? active.release : active.direct[path];
    if (version === undefined) return env.ASSETS.fetch(request);
    if (version === null) return new Response(null, {status: 404});
    if (!releaseId.test(version)) throw new Error("Invalid asset release");
    const key = artifact ? `_release/${version}/${artifact}` : version + path;
    const object = request.method === "HEAD" ? await env.DATA.head(key) : await env.DATA.get(key);
    if (!object) return new Response("Published object unavailable", {status: 503});
    const headers = new Headers();
    object.writeHttpMetadata(headers);
    headers.set("Cache-Control", "no-cache");
    headers.set("ETag", object.httpEtag);
    if (request.headers.get("If-None-Match") === object.httpEtag) {
      return new Response(null, {status: 304, headers});
    }
    return new Response(object.body ?? null, {headers, encodeBody: "manual"});
  },
};
