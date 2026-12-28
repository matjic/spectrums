import test from "node:test";
import assert from "node:assert/strict";
import {parseSenatePage, senateSource} from "../worker/senate-source.mjs";

const link = number => `<a href="/legislative/LIS/roll_call_votes/vote1201/vote_120_1_0000${number}.htm">${number}</a>`;
const page = `<h1>Roll Call Votes 120th Congress - 1st Session (2027)</h1><table>${link(2)}${link(1)}</table>`;

test("a denied XML request falls back to the Senate's own session table", async () => {
  const report = await senateSource(2027, false, async (url, options) => {
    assert.match(options.headers["User-Agent"], /spectrums/);
    return url.endsWith(".xml") ? new Response(null, {status: 403}) : new Response(page);
  });
  assert.equal(report.indexed, 2);
  assert.equal(report.highest, 2);
  assert.match(report.source, /vote_menu_120_1.htm$/);
  assert.throws(() => parseSenatePage(page, 2028));
  assert.throws(() => parseSenatePage(page.replace(link(1), ""), 2027));
  assert.throws(() => parseSenatePage(page.replace("1201", "1192"), 2027));
});

test("a missing XML index counts as empty only for an unpublished chamber", async () => {
  const missing = async () => new Response(null, {status: 404});
  assert.equal((await senateSource(2027, true, missing)).indexed, 0);
  await assert.rejects(senateSource(2027, false, missing), /404/);
  await assert.rejects(senateSource(2027, true, async () => new Response(null, {status: 403})), /403/);
});
