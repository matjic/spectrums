import assert from "node:assert/strict";
import test from "node:test";
import {
  checkCoverage, compareCoverage, currentSessionYear, houseIndexUrl, parseHouseIndex,
  parseSenateIndex, senateIndexUrl, sessionCoverage,
} from "../worker/refresh-coverage.mjs";

test("the outgoing Congress owns the session until noon Eastern on January 3", () => {
  assert.equal(currentSessionYear(new Date("2027-01-03T16:59:59Z")), 2026);
  assert.equal(currentSessionYear(new Date("2027-01-03T17:00:00Z")), 2027);
  assert.equal(currentSessionYear(new Date("2028-01-01T01:00:00Z")), 2028);
  assert.match(houseIndexUrl(2026), /CongressNum=119&Session=2nd$/);
  assert.match(senateIndexUrl(2027), /vote_menu_120_1\.xml$/);
});

test("reads official counts and rejects unexpected session or pagination", () => {
  const houseHtml = '<div class="pagination_info">1 - 2 of 383 Results</div>'
    + '<a href="/Votes/2026383">383</a><a href="/Votes/2026383?source=index">View</a>'
    + '<a href="/Votes/2026382">382</a>';
  assert.deepEqual(parseHouseIndex(houseHtml, 2026), {indexed: 383, highest: 383});
  assert.throws(() => parseHouseIndex(houseHtml, 2025));
  assert.throws(() => parseHouseIndex('<div class="pagination_info">1 - 0 of 0 Results</div>', 2026));
  const senateXml = "<vote_summary><congress>119</congress><session>2</session><congress_year>2026</congress_year>"
    + "<votes><vote><vote_number>00002</vote_number></vote><vote><vote_number>00001</vote_number></vote>"
    + "<vote><vote_number>00001</vote_number></vote></votes></vote_summary>";
  assert.deepEqual(parseSenateIndex(senateXml, 2026), {indexed: 2, highest: 2});
  assert.throws(() => parseSenateIndex(senateXml, 2027));
});

test("distinguishes a fresh release, new rolls, and a regressed index", () => {
  const house = {indexed: 383, highest: 383};
  const senate = {indexed: 340, highest: 340};
  const baseline = sessionCoverage([
    {chamber: "house", year: 2026, imported: 383, missing: 0, ...house},
    {chamber: "senate", year: 2026, imported: 340, missing: 0, ...senate},
  ]);
  assert.equal(compareCoverage(baseline, house, senate, 2026).status, "up-to-date");
  assert.equal(compareCoverage(baseline, {indexed: 384, highest: 384}, senate, 2026).status, "update-available");
  assert.equal(compareCoverage(baseline, {indexed: 382, highest: 382}, senate, 2026).status, "index-regressed");
});

test("recognizes empty indexes only when waiting for the first roll", () => {
  const empty = {indexed: 0, highest: 0};
  const html = '<div class="pagination_info">1 - 0 of 0 Results</div>';
  const xml = "<vote_summary><congress>120</congress><session>1</session><congress_year>2027</congress_year>"
    + "<votes/></vote_summary>";
  assert.deepEqual(parseHouseIndex(html, 2027, true), empty);
  assert.deepEqual(parseSenateIndex(xml, 2027, true), empty);
  assert.throws(() => parseHouseIndex(html + '<a href="/Votes/20261">1</a>', 2027, true));
  assert.throws(() => parseHouseIndex("Unavailable", 2027, true));
  assert.throws(() => parseSenateIndex(xml, 2028, true));
  assert.throws(() => parseSenateIndex(xml, 2027));
  assert.throws(() => parseSenateIndex(xml.replace("<votes/>", "<votes><vote/></votes>"), 2027, true));
});

function row(chamber, year, count) {
  return {chamber, year, indexed: count, highest: count, imported: count, missing: 0};
}

test("the latest partial session is never discarded in favor of a previous complete year", () => {
  const previous = [row("house", 2026, 383), row("senate", 2026, 340)];
  const house = row("house", 2027, 1);
  const latest = sessionCoverage([...previous, house]);
  assert.equal(latest.year, 2027);
  assert.equal(latest.senate.imported, 0);
  assert.deepEqual(latest.house, house);
  assert.throws(() => sessionCoverage([...previous, {...house, highest: null}]));
  assert.throws(() => sessionCoverage([...previous, house, house]));
});

test("finish outstanding votes and reject regressed indexes before advancing the session", async () => {
  const published = sessionCoverage([row("house", 2026, 383), row("senate", 2026, 340)]);
  for (const [next, status] of [[384, "update-available"], [382, "index-regressed"]]) {
    const report = await checkCoverage(published, 2027, (chamber, year, allowEmpty) => {
      assert.equal(year, 2026);
      assert.equal(allowEmpty, false);
      return row(chamber, year, chamber === "house" ? next : 340);
    });
    assert.equal(report.status, status);
    assert.equal(report.checkedSessionYear, 2026);
  }
});

test("the second session starts from zero, but skipped and unsupported sessions require intervention", async () => {
  const published = sessionCoverage([row("house", 2027, 2), row("senate", 2027, 3)]);
  const current = await checkCoverage(published, 2028, (chamber, year, allowEmpty) => {
    assert.equal(allowEmpty, year === 2028);
    return year === 2028 ? row(chamber, year, 1) : published[chamber];
  });
  assert.deepEqual(current.changedChambers, ["house", "senate"]);
  assert.equal(current.checkedSessionYear, 2028);
  for (const [previous, target] of [[2026, 2028], [2028, 2029], [2027, 2026]]) {
    const baseline = sessionCoverage([row("house", previous, 2), row("senate", previous, 3)]);
    const report = await checkCoverage(baseline, target, assert.fail);
    assert.equal(report.status, "rollover-required");
  }
});
