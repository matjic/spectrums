import { test } from "node:test";
import assert from "node:assert/strict";
import { fetchGroups } from "../src/groups.mjs";
import { fetchNeighbors } from "../src/neighbors.mjs";

test("reads groups and neighbors from the selected release or live API", async (t) => {
  const urls = [];
  const originalFetch = globalThis.fetch;
  t.after(() => {
    delete globalThis.document;
    globalThis.fetch = originalFetch;
  });
  globalThis.document = { documentElement: { dataset: { static: "1" } } };
  globalThis.fetch = async (url) => {
    urls.push(url);
    return { ok: true, json: async () => url.endsWith("A000001.json") ? null : {} };
  };

  assert.deepEqual(await fetchGroups(118, "senate"), {});
  assert.equal(await fetchNeighbors(118, "A000001", "senate"), null);
  delete globalThis.document.documentElement.dataset.static;
  assert.deepEqual(await fetchGroups(118, "senate"), {});
  assert.deepEqual(await fetchNeighbors(118, "A000001", "senate"), {});
  assert.deepEqual(urls, [
    "/panels/senate/groups/118.json",
    "/panels/senate/neighbors/118/A000001.json",
    "/archive/groups/118?chamber=senate",
    "/archive/spectrum/118/neighbors/A000001?chamber=senate",
  ]);
});
