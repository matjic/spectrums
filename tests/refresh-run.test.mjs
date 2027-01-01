import assert from "node:assert/strict";
import test from "node:test";
import {coverageUrl, houseIndexUrl, senateIndexUrl} from "../worker/refresh-coverage.mjs";
import {runRefresh} from "../worker/refresh-run.mjs";

function fixture(t) {
  t.mock.method(console, "log", () => {});
  const rows = [];
  function publish(chamber, year) {
    rows.push({chamber, year, imported: 1, indexed: 1, highest: 1, missing: 0});
  }
  publish("house", 2026);
  publish("senate", 2026);
  const responses = new Map();
  function firstVote(chamber, year) {
    if (chamber === "house") {
      responses.set(houseIndexUrl(year), '<div class="pagination_info">1 - 1 of 1 Result</div>'
        + `<a href="/Votes/${year}1">View</a>`);
    } else {
      const [congress, session] = year === 2027 ? [120, 1] : [119, 2];
      responses.set(senateIndexUrl(year), `<vote_summary><congress>${congress}</congress><session>${session}</session>`
        + `<congress_year>${year}</congress_year><votes><vote><vote_number>00001</vote_number></vote></votes></vote_summary>`);
    }
  }
  firstVote("house", 2026);
  firstVote("senate", 2026);
  t.mock.method(globalThis, "fetch", async url => {
    if (url === coverageUrl) return Response.json(rows);
    const body = responses.get(url);
    return body ? new Response(body) : new Response(null, {status: 404});
  });
  const releases = [];
  const container = {
    startRelease: (...args) => releases.push(args),
    inspectRelease: () => ({status: releases.at(-1)[3] ? "rehearsal-complete" : "published"}),
  };
  const env = {PUBLISH_AUTOMATICALLY: "true", RELEASE_CONTAINER: {getByName: () => container}};
  const step = {do: (...args) => args.at(-1)()};
  const run = (payload = {}) =>
    runRefresh({timestamp: new Date("2027-01-04T08:15:00Z"), instanceId: "daily", payload}, step, env);
  return {firstVote, publish, responses, run, releases, env};
}

for (const [first, second] of [["house", "senate"], ["senate", "house"]]) {
  test(`a new Congress can open with only the ${first} index available`, async t => {
    const {firstVote, publish, run, releases} = fixture(t);
    assert.equal((await run()).status, "awaiting-first-vote");
    firstVote(first, 2027);
    assert.equal((await run()).status, "published");
    publish(first, 2027);
    assert.equal((await run()).status, "up-to-date");
    firstVote(second, 2027);
    assert.equal((await run()).status, "published");
    assert.deepEqual(releases, [
      ["update-daily", 2027, [first], false],
      ["update-daily", 2027, [second], false],
    ]);
  });
}

test("a missing previously published index or malformed first index prevents publication", async t => {
  const {firstVote, publish, responses, run, releases} = fixture(t);
  firstVote("senate", 2027);
  responses.set(houseIndexUrl(2027), "unexpected HTML");
  await assert.rejects(run(), /Unexpected House Clerk/);
  publish("house", 2027);
  responses.delete(houseIndexUrl(2027));
  await assert.rejects(run(), /HTTP 404/);
  assert.deepEqual(releases, []);
});

test("paused publication permits only a valid private rehearsal with votes", async t => {
  const {env, firstVote, run, releases} = fixture(t);
  env.PUBLISH_AUTOMATICALLY = "false";
  firstVote("house", 2027);
  assert.equal((await run()).status, "update-available");
  assert.equal((await run({rehearse: "senate"})).status, "awaiting-first-vote");
  await assert.rejects(run({rehearse: "typo"}), /rehearsal/);
  assert.equal((await run({rehearse: "house"})).status, "rehearsal-complete");
  assert.deepEqual(releases, [["update-daily", 2027, ["house"], true]]);
});

test("an explicit tally rebuild uses the checkpoint without syncing votes", async t => {
  const {run, releases, env} = fixture(t);
  assert.equal((await run({rebuildTallies:true})).status, "published");
  assert.deepEqual(releases, [["update-daily", 2026, ["rebuild-tallies"], false]]);
  env.PUBLISH_AUTOMATICALLY = "false";
  await assert.rejects(run({rebuildTallies:true}), /enabled publication/);
});
