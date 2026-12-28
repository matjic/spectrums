import assert from "node:assert/strict";
import {createHash} from "node:crypto";
import {readFile} from "node:fs/promises";
import {test} from "node:test";
import {gzipSync, gunzipSync} from "node:zlib";
import {activeReleaseKey} from "../worker/release-state.mjs";
import site from "../worker/rolling-site.mjs";

// Supply the Cloudflare runtime primitives while exercising the actual gateway,
// Durable Object, release state, and public request handler in Node.
const moduleUrl = new URL("../worker/release-container.mjs", import.meta.url);
const code = (await readFile(moduleUrl, "utf8"))
  .replace('import {DurableObject, WorkerEntrypoint} from "cloudflare:workers";', `
    class WorkerEntrypoint {
      constructor(ctx, env) { Object.assign(this, {ctx, env}); }
    }
    const DurableObject = WorkerEntrypoint;
    class FixedLengthStream extends TransformStream { constructor() { super(); } }
  `)
  .replace('"./release-state.mjs"', JSON.stringify(new URL("./release-state.mjs", moduleUrl)));
const {ReleaseContainer, ReleaseGateway} = await import("data:text/javascript," + encodeURIComponent(code));

const digest = body => createHash("sha256").update(body).digest("hex");
const coverage = "/archive/coverage.json";
const release = "update-test";
const snapshot = gzipSync('[{"chamber":"house","year":2027,"imported":1}]');

class Bucket extends Map {
  head(key) { return this.get(key); }

  async put(key, input, {onlyIf, sha256, customMetadata, httpMetadata} = {}) {
    const body = Buffer.from(await new Response(input).arrayBuffer());
    const current = this.get(key);
    if (onlyIf?.get("If-None-Match") === "*" && current) return null;
    if (onlyIf?.has("If-Match") && onlyIf.get("If-Match") !== current?.httpEtag) return null;
    const etag = digest(body);
    if (sha256) assert.equal(sha256, etag);
    const object = {
      body, size: body.length, etag, httpEtag: '"' + etag + '"', customMetadata,
      json: () => JSON.parse(body),
      writeHttpMetadata(headers) {
        if (httpMetadata.contentEncoding) headers.set("Content-Encoding", httpMetadata.contentEncoding);
        headers.set("Content-Type", httpMetadata.contentType);
      },
    };
    this.set(key, object);
    return object;
  }
}

function fixture() {
  const env = {
    DATA: new Bucket(), ARCHIVE_CHECKPOINTS: new Bucket(),
    RELEASE_SOURCE: {fetch: () => new Response("source")},
  };
  const storage = new Map();
  storage.put = storage.set;
  storage.setAlarm = time => storage.set("alarm", time);
  storage.deleteAlarm = () => storage.delete("alarm");
  const container = {
    start() { this.running = true; },
    destroy() { this.running = false; },
    setInactivityTimeout() {},
    interceptOutboundHttp(host, gateway) {
      this.request = (path, init) => gateway.fetch(new Request("http://" + host + path, init));
    },
    exec(command) {
      if (command[1] === "scripts/start_cloud_refresh.sh") this.args = command.slice(2);
      const stdout = Buffer.from(command[1] === "-c" ? this.log : "");
      return {output: () => ({exitCode: 0, stdout})};
    },
    log: "progress|Building\n",
  };
  const ctx = {storage, container, exports: {ReleaseGateway: context => new ReleaseGateway(context, env)}};
  const worker = new ReleaseContainer(ctx, env);
  const upload = async (path, body) => (await container.request(path, {
    method: "PUT", body, headers: {"Content-Length": Buffer.byteLength(body), "X-Content-SHA256": digest(body)},
  })).status;
  async function stage(id, checkpoint = true) {
    const manifest = JSON.stringify({[coverage]: id});
    for (const [path, body] of [
      ["/release" + coverage, snapshot],
      ["/artifact/manifest.json", manifest],
      ["/artifact/cloudflare-data.mjs", "export default {}"],
      ["/artifact/archive.html", "<html></html>"],
      ["/artifact/direct.json", manifest],
      ["/checkpoint/part-000", id],
    ]) assert.equal(await upload(path, body), 201, path);
    if (checkpoint) {
      const parts = [{name: "part-000", bytes: id.length, sha256: digest(id)}];
      const meta = {format: "pgcustom", postgres_major: 19, sha256: digest(id), parts};
      assert.equal(await upload("/checkpoint/manifest.json", JSON.stringify(meta)), 201);
    }
    container.log = "exit|0\nstaged-objects|1\n";
  }
  return {worker, env, container, storage, stage, upload};
}

test("promote a verified release, serve it and resume from its private checkpoint", async () => {
  const {env, worker, storage, container, stage, upload} = fixture();
  await env.ARCHIVE_CHECKPOINTS.put("bootstrap/2026-12-22/part-000", "bootstrap");
  await worker.startRelease(release, 2027, ["house"], false);
  assert.deepEqual(container.args, [release, "2027", "0", "0", "house"]);
  assert.equal(await (await container.request("/previous/checkpoint/part-000")).text(), "bootstrap");
  assert.deepEqual(await worker.inspectRelease(release), {status: "building", stage: "Building"});
  await assert.rejects(worker.startRelease("update-other", 2027, ["senate"], false), /already|building/);
  await stage(release);
  assert.equal(await upload("/release" + coverage, snapshot), 201);
  assert.equal(await upload("/release" + coverage, "different"), 409);
  assert.equal(env.DATA.has(activeReleaseKey), false);
  const result = {status: "published", release, count: 1};
  assert.deepEqual(await worker.inspectRelease(release), result);
  assert.deepEqual(await worker.inspectRelease(release), result);
  assert.equal(storage.has("alarm"), false);
  assert.equal(container.running, false);
  const response = await site.fetch(new Request("https://spectrums.matj.io" + coverage), env);
  assert.equal(response.headers.get("Content-Encoding"), "gzip");
  assert.deepEqual(gunzipSync(await response.arrayBuffer()), gunzipSync(snapshot));
  assert.equal(env.DATA.has("checkpoints/" + release + "/part-000"), false);

  const next = "update-second";
  await worker.startRelease(next, 2027, ["senate"], false);
  assert.deepEqual(container.args, [next, "2027", "1", "0", "senate"]);
  assert.equal(await (await container.request("/previous/checkpoint/part-000")).text(), release);
  assert.deepEqual(await (await container.request("/previous/manifest")).json(), {[coverage]: release});
  await stage(next);
  assert.equal((await worker.inspectRelease(next)).status, "published");
  assert.equal(env.DATA.get(activeReleaseKey).json().release, next);
});

test("rehearsal stages data, pointer and checkpoint privately", async () => {
  const {env, worker, container, stage} = fixture();
  await env.DATA.put(activeReleaseKey, JSON.stringify({release: "update-live"}));
  await worker.startRelease(release, 2027, ["senate"], true);
  assert.deepEqual(container.args, [release, "2027", "1", "1", "senate"]);
  await stage(release);
  assert.equal((await worker.inspectRelease(release)).status, "rehearsal-complete");
  assert.equal(env.DATA.size, 1);
  assert.equal(env.DATA.get(activeReleaseKey).json().release, "update-live");
  const prefix = "rehearsals/" + release + "/";
  assert.equal(env.ARCHIVE_CHECKPOINTS.get(prefix + activeReleaseKey).json().release, release);
  assert.ok(env.ARCHIVE_CHECKPOINTS.has(prefix + release + coverage));
  assert.ok(env.ARCHIVE_CHECKPOINTS.has("checkpoints/" + release + "/manifest.json"));
});

test("stale publication cannot overwrite a newer pointer", async () => {
  const {worker, env, stage} = fixture();
  for (const id of ["update-first", "update-next"]) {
    await worker.startRelease(id, 2027, ["house"], false);
    await stage(id);
    const winner = JSON.stringify({release: id + "-winner"});
    await env.DATA.put(activeReleaseKey, winner);
    await assert.rejects(worker.inspectRelease(id), /newer release/);
    assert.equal((await worker.inspectRelease(id)).status, "failed");
    assert.equal(env.DATA.get(activeReleaseKey).body.toString(), winner);
  }
});

test("missing checkpoint and interrupted build leave the static fallback active", async () => {
  const {worker, env, container, stage} = fixture();
  await worker.startRelease(release, 2027, ["house"], false);
  await stage(release, false);
  await assert.rejects(worker.inspectRelease(release), /Incomplete publication/);
  await worker.startRelease("update-interrupted", 2027, ["house"], false);
  await worker.alarm();
  assert.equal((await worker.inspectRelease("update-interrupted")).status, "timed-out");
  assert.equal(container.running, false);
  assert.equal(env.DATA.has(activeReleaseKey), false);
});

test("empty refresh and failed checkpoint dump both preserve the previous release", async () => {
  const {worker, env, container, stage} = fixture();
  await env.DATA.put(activeReleaseKey, JSON.stringify({release: "update-live"}));
  await worker.startRelease(release, 2027, ["house"], false);
  container.log = "exit|0\n";
  assert.deepEqual(await worker.inspectRelease(release), {status: "no-new-rolls", checkedSessionYear: 2027});

  const retry = "update-retry";
  await worker.startRelease(retry, 2027, ["house"], false);
  await stage(retry, false);
  container.log = "exit|1\nstaged-objects|1\npg_dump failed\n";
  await assert.rejects(worker.inspectRelease(retry), /pg_dump failed/);
  assert.equal(env.DATA.get(activeReleaseKey).json().release, "update-live");
  assert.equal(container.running, false);
});
