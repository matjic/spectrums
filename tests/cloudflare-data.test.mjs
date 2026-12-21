import assert from "node:assert/strict";
import test from "node:test";
import {localAsset, memberRows, dataFetch} from "../worker/data.mjs";

test("common views are local and other maps use the R2 data domain", () => {
  assert.equal(localAsset("/maps/house/passage/118/sign.json"), true);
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
