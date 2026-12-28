import assert from "node:assert/strict";
import {readFile} from "node:fs/promises";
import test from "node:test";
import {localAsset, memberRows, dataFetch} from "../worker/data.mjs";
import uploadWorker from "../worker/upload.mjs";

test("common views are local and other maps use the R2 data domain", () => {
  assert.equal(localAsset("/maps/house/passage/118/sign.json"), true);
  assert.equal(localAsset("/maps/senate/passage/120/sign.json"), true);
  assert.equal(localAsset("/maps/house/passage/120/aligned.json"), false);
  assert.equal(localAsset("/maps/house/passage,amendment/118/sign.json"), false);
  assert.equal(localAsset("/data/history/house/passage/totals.json"), true);
  assert.equal(localAsset("/data/history/house/passage/members/23.json"), false);
  assert.equal(localAsset("/archive/records/J000298.json"), false);
  assert.equal(localAsset("/archive/records/J000298/2024.json"), false);
});

test("reconstruct only the selected member, in original order", () => {
  const sample = {
    rolls: [{number: 7}, {number: 8}, {number: 9}],
    members: {X: [{name:"A"}, [{choice:"Yea"}, {choice:"Nay"}], [2, 0], "BA"]},
  };
  const rolls = [{number:9, choice:"Nay"}, {number:7, choice:"Yea"}];
  assert.deepEqual(memberRows(sample, "X", false), rolls);
  assert.deepEqual(memberRows(sample, "X", true), {name:"A", rolls});
  assert.equal(memberRows(sample, "__proto__", true), null);
});

test("roll requests map to the right shared tables", async t => {
  const previous = globalThis.fetch;
  t.after(() => { globalThis.fetch = previous; delete globalThis.location; });
  globalThis.location = {origin:"https://spectrums.matj.io"};
  const urls = [];
  globalThis.fetch = async path => {
    urls.push(path);
    return Response.json({rolls: [], members: {}});
  };
  for (const path of ["/archive/historical/house/12/icpsr-99.json", "/archive/records/J000298/2026.json"]) {
    assert.equal((await dataFetch(path)).status, 404);
  }
  assert.deepEqual(urls, ["https://data.spectrums.matj.io/v1/rolls/house/12.json",
    "https://data.spectrums.matj.io/v1/rolls/modern/2026.json"]);
});

test("an update routes current objects to its prefix and keeps 1801 on v1", async t => {
  const previous = globalThis.fetch;
  t.after(() => { globalThis.fetch = previous; delete globalThis.location; });
  globalThis.location = {origin:"https://spectrums.matj.io"};
  const source = await readFile(new URL("../worker/data.mjs", import.meta.url), "utf8");
  const manifest = {
    "/rolls/modern/2026.json": "update-2026-12-22",
    "/maps/house/passage/119/sign.json": "update-2026-12-22",
    "/maps/house/passage/120/sign.json": "update-2027-01-04",
    "/rolls/modern/2027.json": "update-2027-01-04",
    "/panels/house/neighbors/119/A000001.json": null,
  };
  const code = source.replace("/* release manifest */ {}", JSON.stringify(manifest));
  const release = await import("data:text/javascript," + encodeURIComponent(code));
  const urls = [];
  globalThis.fetch = async path => {
    urls.push(path);
    return Response.json({rolls: [{number: 383}], members: {A000001: [{}, [{choice:"Yea"}], [0], "A"]}});
  };
  const rows = await release.dataFetch("/archive/records/A000001/2026.json");
  assert.deepEqual(await rows.json(), [{number: 383, choice:"Yea"}]);
  await release.dataFetch("/maps/house/passage/7/sign.json");
  await release.dataFetch("/archive/historical/house/7/A000001.json");
  await release.dataFetch("/maps/house/passage/119/sign.json");
  await release.dataFetch("/maps/house/passage/120/sign.json");
  await release.dataFetch("/archive/records/A000001/2027.json");
  assert.equal((await release.dataFetch("/panels/house/neighbors/119/A000001.json")).status, 404);
  assert.deepEqual(urls, [
    "https://data.spectrums.matj.io/update-2026-12-22/rolls/modern/2026.json",
    "https://data.spectrums.matj.io/v1/maps/house/passage/7/sign.json",
    "https://data.spectrums.matj.io/v1/rolls/house/7.json",
    "https://data.spectrums.matj.io/update-2026-12-22/maps/house/passage/119/sign.json",
    "https://data.spectrums.matj.io/update-2027-01-04/maps/house/passage/120/sign.json",
    "https://data.spectrums.matj.io/update-2027-01-04/rolls/modern/2027.json",
  ]);
});

test("incremental preview uploads use an immutable write and verify a retry", async () => {
  const digest = "a".repeat(64);
  const key = "update-test/rolls/modern/2026.json";
  const entries = new TextEncoder().encode(JSON.stringify([[key, 0, 2, digest]]));
  const body = new Uint8Array(entries.length + 6);
  new DataView(body.buffer).setUint32(0, entries.length, true);
  body.set(entries, 4);
  body.set([1, 2], entries.length + 4);
  const attempt = () => new Request("http://localhost", {
    method: "POST", headers: {"X-Upload-Key": "test-key"}, body,
  });
  let stored;
  const DATA = {
    async put(name, value, options) {
      assert.equal(name, key);
      assert.deepEqual([...value], [1, 2]);
      assert.equal(options.onlyIf.get("if-none-match"), "*");
      assert.equal(options.sha256, digest);
      if (stored) return null;
      stored = {size: value.length, customMetadata: options.customMetadata};
      return stored;
    },
    async head() { return stored; },
  };
  const env = {UPLOAD_KEY: "test-key", UPLOAD_PREFIX: "update-test/", DATA};
  assert.equal((await uploadWorker.fetch(attempt(), env)).status, 200);
  assert.equal((await uploadWorker.fetch(attempt(), env)).status, 200);
  stored.customMetadata.sha256 = "different";
  await assert.rejects(uploadWorker.fetch(attempt(), env), /Existing object differs/);
});
