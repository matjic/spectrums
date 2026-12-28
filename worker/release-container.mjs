import {DurableObject, WorkerEntrypoint} from "cloudflare:workers";
import {activeRelease, activeReleaseKey, bootstrapRelease, releaseId} from "./release-state.mjs";

const inputHost = "spectrums-release.internal";
const work = "/tmp/spectrums-release";
const decoder = new TextDecoder();
const bootstrap = "bootstrap/2026-12-22";
const part = /^(?:manifest\.json|part-\d{3})$/;
const dataPath = /^\/[\w.,/-]+\.json$/;
const artifacts = {
  "manifest.json": "application/json",
  "direct.json": "application/json",
  "cloudflare-data.mjs": "text/javascript; charset=utf-8",
  "archive.html": "text/html; charset=utf-8",
};

async function objectResponse(bucket, key) {
  const object = await bucket.get(key);
  if (!object) return new Response(null, {status: 404});
  return new Response(object.body, {headers: {"Content-Length": String(object.size)}});
}

async function store(request, bucket, key, httpMetadata) {
  const sha256 = request.headers.get("X-Content-SHA256");
  const length = Number(request.headers.get("Content-Length"));
  if (!request.body || !/^[a-f0-9]{64}$/.test(sha256) || !Number.isSafeInteger(length)
      || length < 1 || length > 64 * 1024 * 1024) {
    return new Response(null, {status: 400});
  }
  const options = {sha256, customMetadata: {sha256}, httpMetadata,
    onlyIf: new Headers({"If-None-Match": "*"})};
  const stream = new FixedLengthStream(length);
  const [object] = await Promise.all([
    bucket.put(key, stream.readable, options),
    request.body.pipeTo(stream.writable),
  ]);
  const stored = object ?? await bucket.head(key);
  return new Response(null, {
    status: stored?.size === length && stored.customMetadata?.sha256 === sha256 ? 201 : 409,
  });
}

export class ReleaseGateway extends WorkerEntrypoint {
  async fetch(request) {
    const url = new URL(request.url);
    const path = decodeURIComponent(url.pathname);
    if (path.includes("..") || path.includes("//")) return new Response(null, {status: 400});
    const {release, previous, rehearsal} = this.ctx.props;
    const {DATA, ARCHIVE_CHECKPOINTS} = this.env;
    if (request.method === "GET") {
      if (path === "/list") {
        const prefix = url.searchParams.get("prefix") ?? "";
        if (!/^\/(panels\/\w+\/neighbors\/\d+|archive\/ideas\/data)\/$/.test(prefix)) {
          return new Response(null, {status: 400});
        }
        const cursor = url.searchParams.get("cursor") || undefined;
        const listed = await DATA.list({prefix: "v1" + prefix, cursor});
        return Response.json({keys: listed.objects.map(object => object.key.slice(2))
          .filter(key => key.endsWith(".json")), cursor: listed.truncated ? listed.cursor : null});
      }
      if (path === "/previous/manifest" && previous) {
        return objectResponse(DATA, `_release/${previous}/manifest.json`);
      }
      if (path.startsWith("/previous/checkpoint/")) {
        const name = path.slice(21);
        if (part.test(name)) {
          const prefix = !previous || previous === bootstrapRelease ? bootstrap : `checkpoints/${previous}`;
          return objectResponse(ARCHIVE_CHECKPOINTS, `${prefix}/${name}`);
        }
      }
      const match = path.match(/^\/data\/(v1|update-[a-z0-9-]+)(\/.*)$/);
      if (match && dataPath.test(match[2])) return objectResponse(DATA, match[1] + match[2]);
    }
    if (request.method === "PUT") {
      const destination = rehearsal ? ARCHIVE_CHECKPOINTS : DATA;
      const prefix = rehearsal ? `rehearsals/${release}/` : "";
      if (path.startsWith("/release") && dataPath.test(path.slice(8))) {
        return store(request, destination, prefix + release + path.slice(8), {
          contentType: "application/json", contentEncoding: "gzip",
          cacheControl: "public, max-age=31536000, immutable",
        });
      }
      const name = path.slice(10);
      if (path.startsWith("/artifact/") && Object.hasOwn(artifacts, name)) {
        return store(request, destination, `${prefix}_release/${release}/${name}`, {
          contentType: artifacts[name],
        });
      }
      const checkpoint = path.slice(12);
      if (path.startsWith("/checkpoint/") && part.test(checkpoint)) {
        return store(request, ARCHIVE_CHECKPOINTS, `checkpoints/${release}/${checkpoint}`);
      }
    }
    return new Response(null, {status: 404});
  }
}

export class ReleaseContainer extends DurableObject {
  async startRelease(release, year, chambers, rehearsal) {
    if (!releaseId.test(release)) throw new Error("Invalid release ID");
    if (this.starting) throw new Error("A release is starting");
    this.starting = true;
    try {
      const previousJob = await this.ctx.storage.get("job");
      if (previousJob?.release === release) return {status: "started"};
      if (previousJob && !previousJob.result) throw new Error("Another release is building");
      const container = this.ctx.container;
      if (container.running) throw new Error("Another container is running");
      const active = await activeRelease(this.env.DATA);
      const archive = await this.env.RELEASE_SOURCE.fetch("https://assets.invalid/release-source.tar.gz");
      if (!archive.ok || !archive.body) throw new Error("Release source bundle unavailable");
      await this.ctx.storage.setAlarm(Date.now() + 45 * 60_000);
      try {
        container.start({image: "cloudflare/debian-trixie", entrypoint: ["sleep", "infinity"],
          instance: "standard-4", enableInternet: true});
        await container.setInactivityTimeout(180_000);
        await container.interceptOutboundHttp(inputHost, this.ctx.exports.ReleaseGateway({
          props: {release, previous: active?.release ?? null, rehearsal},
        }));
        await this.#exec(["mkdir", "-p", work]);
        await this.#exec(["tar", "-xzf", "-", "-C", work], {stdin: archive.body});
        await this.#exec(["sh", "scripts/start_cloud_refresh.sh", release, String(year),
          active ? "1" : "0", rehearsal ? "1" : "0", ...chambers], {cwd: work});
        await this.ctx.storage.put("job", {release, year, rehearsal, etag: active?.etag ?? null});
      } catch (error) {
        await this.#stop();
        throw error;
      }
      return {status: "started"};
    } finally {
      this.starting = false;
    }
  }

  async inspectRelease(release) {
    const job = await this.ctx.storage.get("job");
    if (job?.release !== release) throw new Error("Release lease no longer exists");
    if (job.result) return job.result;
    let result;
    try {
      if (!this.ctx.container.running) throw new Error("Release container stopped");
      await this.ctx.container.setInactivityTimeout(180_000);
      const output = await this.#exec(["sh", "-c",
        'if [ -f build.exit ]; then printf "exit|"; cat build.exit; ' +
        'grep "^staged-objects|" build.stdout || :; ' +
        'if [ "$(cat build.exit)" -ne 0 ]; then tail -c 1600 build.stdout; tail -c 2800 build.stderr; fi; ' +
        'else grep "^progress|" build.stdout 2>/dev/null | tail -1; fi'], {cwd: work});
      const exit = output.match(/^exit\|(\d+)$/m);
      if (!exit) return {status: "building", stage: output.trim().replace(/^progress\|/, "")};
      if (exit[1] !== "0") throw new Error("Release build failed:\n" + output);
      const count = Number(output.match(/^staged-objects\|(\d+)$/m)?.[1]);
      result = {status: "no-new-rolls", checkedSessionYear: job.year};
      if (Number.isInteger(count)) {
        await this.#finish(job);
        result = {status: job.rehearsal ? "rehearsal-complete" : "published", release, count};
      }
      await this.ctx.storage.put("job", {...job, result});
    } catch (error) {
      await this.ctx.storage.put("job", {...job, result: {status: "failed", message: error.message}});
      await this.#stop();
      throw error;
    }
    await this.#stop();
    return result;
  }

  async #finish({release, rehearsal, etag}) {
    const {DATA, ARCHIVE_CHECKPOINTS} = this.env;
    const destination = rehearsal ? ARCHIVE_CHECKPOINTS : DATA;
    const prefix = rehearsal ? `rehearsals/${release}/` : "";
    const directObject = await destination.get(`${prefix}_release/${release}/direct.json`);
    const checkpoint = await ARCHIVE_CHECKPOINTS.head(`checkpoints/${release}/manifest.json`);
    if (!directObject || !checkpoint) throw new Error("Incomplete publication");
    const direct = await directObject.json();
    const pointer = rehearsal ? `${prefix}${activeReleaseKey}` : activeReleaseKey;
    const onlyIf = new Headers(!rehearsal && etag ? {"If-Match": `"${etag}"`} : {"If-None-Match": "*"});
    const published = await destination.put(pointer, JSON.stringify({release, direct}),
      {onlyIf, httpMetadata: {contentType: "application/json", cacheControl: "no-store"}});
    if (!published) {
      // A completed retry might see its own pointer already present.
      const current = await destination.get(pointer);
      if (!current || (await current.json()).release !== release) {
        throw new Error("A newer release was already published");
      }
    }
  }

  async #exec(command, options) {
    const child = await this.ctx.container.exec(command, options);
    const {exitCode, stdout, stderr} = await child.output();
    const output = decoder.decode(stdout);
    if (exitCode) {
      throw new Error(`${command[0]} failed (${exitCode})\n${output.slice(-1600)}\n${decoder.decode(stderr).slice(-2500)}`);
    }
    return output;
  }

  async #stop() {
    if (this.ctx.container.running) await this.ctx.container.destroy();
    await this.ctx.storage.deleteAlarm();
  }

  async alarm() {
    const job = await this.ctx.storage.get("job");
    if (job && !job.result) {
      await this.ctx.storage.put("job", {...job, result: {status: "timed-out"}});
    }
    await this.#stop();
  }
}
