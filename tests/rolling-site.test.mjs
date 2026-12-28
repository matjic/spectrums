import assert from "node:assert/strict";
import {test} from "node:test";
import site from "../worker/rolling-site.mjs";
import {activeReleaseKey} from "../worker/release-state.mjs";

const coverage = "/archive/coverage.json";
const oldMap = "/maps/house/passage/7/sign.json";
const newMap = "/maps/house/passage/119/sign.json";
const firstMap = "/maps/senate/passage/120/sign.json";

function fixture(release) {
  const lookups = [];
  const data = new Map(release ? [
    [activeReleaseKey, JSON.stringify({release, direct: {[coverage]: release, [newMap]: null, [firstMap]: release}})],
    [`${release}${firstMap}`, "first session"],
    [`${release}${coverage}`, "latest coverage"],
    [`_release/${release}/cloudflare-data.mjs`, "latest module"],
    [`_release/${release}/archive.html`, "latest archive"],
  ] : []);
  const make = (key, head = false) => {
    lookups.push(key);
    if (!data.has(key)) return null;
    return {
      ...(head ? {} : {body: data.get(key)}),
      json: () => JSON.parse(data.get(key)),
      writeHttpMetadata: headers => headers.set("Content-Type", "application/json"),
      httpEtag: '"test"',
      etag: "test",
    };
  };
  const env = {
    DATA: {get: key => make(key), head: key => make(key, true)},
    ASSETS: {fetch: request => new Response("static " + new URL(request.url).pathname)},
  };
  const fetch = (path, options) => site.fetch(new Request("https://spectrums.matj.io" + path, options), env);
  return {fetch, lookups};
}

test("the currently deployed static release is served until the first promotion", async () => {
  const {fetch} = fixture();
  for (const path of [coverage, "/cloudflare-data.mjs", "/archive/", oldMap]) {
    assert.equal(await (await fetch(path)).text(), "static " + path);
  }
});

test("one active release selects the module, archive, and current JSON", async () => {
  const {fetch, lookups} = fixture("update-current");
  assert.equal(await (await fetch("/cloudflare-data.mjs")).text(), "latest module");
  assert.equal(await (await fetch("/archive/")).text(), "latest archive");
  const latest = await fetch(coverage);
  assert.equal(await latest.text(), "latest coverage");
  assert.equal(latest.headers.get("Cache-Control"), "no-cache");
  assert.equal((await fetch(coverage, {headers: {"If-None-Match": '"test"'}})).status, 304);
  assert.equal(await (await fetch(coverage, {method: "HEAD"})).text(), "");
  assert.equal((await fetch(newMap)).status, 404);
  assert.equal(await (await fetch(firstMap)).text(), "first session");
  assert.equal(await (await fetch(oldMap)).text(), "static " + oldMap);
  assert(!lookups.includes("update-current" + oldMap));
});
