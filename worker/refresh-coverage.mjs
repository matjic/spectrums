// Compare the published archive with the authoritative session indexes.
export const coverageUrl = "https://spectrums.matj.io/archive/coverage.json";

export function congressSession(year) {
  return {congress: Math.floor((year - 1789) / 2) + 1, session: year % 2 === 1 ? 1 : 2};
}

export function currentSessionYear(date) {
  const year = date.getUTCFullYear();
  // A new Congress starts Jan. 3 at noon Eastern, which is 17:00 UTC in January.
  return year % 2 === 1 && date.getTime() < Date.UTC(year, 0, 3, 17) ? year - 1 : year;
}

const chambers = ["house", "senate"];
const lastSupportedYear = 2028;

function emptySession(year) {
  const empty = chamber => ({year, chamber, indexed: 0, highest: 0, imported: 0, missing: 0, checked_at: null});
  return {year, house: empty("house"), senate: empty("senate")};
}

export function sessionCoverage(rows) {
  if (!Array.isArray(rows) || !rows.length || rows.some(row => !Number.isInteger(row.year))) {
    throw new Error("Expected published session coverage");
  }
  // The first vote in one chamber can precede the other chamber's by days.
  const year = Math.max(...rows.map(row => row.year));
  const session = emptySession(year);
  const seen = new Set();
  for (const row of rows.filter(row => row.year === year)) {
    if (!chambers.includes(row.chamber) || seen.has(row.chamber)) {
      throw new Error(`Unexpected coverage row for ${row.chamber} ${year}`);
    }
    const highest = row.imported === 0 && row.highest === null ? 0 : row.highest;
    if (![row.indexed, row.imported, highest, row.missing].every(n => Number.isSafeInteger(n) && n >= 0)) {
      throw new Error(`Missing index counts for ${row.chamber} ${year}`);
    }
    session[row.chamber] = {...row, highest};
    seen.add(row.chamber);
  }
  return session;
}

export function houseIndexUrl(year) {
  const {congress, session} = congressSession(year);
  return `https://clerk.house.gov/Votes/MemberVotes?Page=1&CongressNum=${congress}&Session=${session === 1 ? "1st" : "2nd"}`;
}

export function senateIndexUrl(year) {
  const {congress, session} = congressSession(year);
  return `https://www.senate.gov/legislative/LIS/roll_call_lists/vote_menu_${congress}_${session}.xml`;
}

export function parseHouseIndex(html, year, allowEmpty = false) {
  const pagination = html.match(/class="pagination_info">(\d+) - (\d+) of (\d+) Results?\b/);
  const rolls = new Set(Array.from(html.matchAll(new RegExp(`href="/Votes/${year}(\\d+)[?"]`, "g")),
    match => Number(match[1])));
  const start = Number(pagination?.[1]), end = Number(pagination?.[2]), total = Number(pagination?.[3]);
  if (allowEmpty && !/href="\/Votes\/\d+/.test(html) &&
      (((start === 0 || start === 1) && end === 0 && total === 0) ||
       (!pagination && /No results found/i.test(html)))) {
    return {indexed: 0, highest: 0};
  }
  if (start !== 1 || end < 1 || rolls.has(0) || rolls.size !== end || end > total) {
    throw new Error(`Unexpected House Clerk index for ${year}`);
  }
  return {indexed: total, highest: Math.max(...rolls)};
}

export function parseSenateIndex(xml, year, allowEmpty = false) {
  const {congress, session} = congressSession(year);
  const tag = name => Number(xml.match(new RegExp(`<${name}>(\\d+)</${name}>`))?.[1]);
  if (tag("congress") !== congress || tag("session") !== session || tag("congress_year") !== year) {
    throw new Error(`Unexpected Senate LIS index for ${year}`);
  }
  const rolls = new Set(Array.from(xml.matchAll(/<vote_number>(\d+)<\/vote_number>/g),
    match => Number(match[1])));
  if (allowEmpty && !rolls.size && !/<vote[>\s/]/.test(xml) && /<votes\s*(?:\/>|>\s*<\/votes>)/.test(xml)) {
    return {indexed: 0, highest: 0};
  }
  if (!rolls.size || rolls.has(0)) throw new Error(`Missing Senate roll numbers for ${year}`);
  return {indexed: rolls.size, highest: Math.max(...rolls)};
}

export function compareCoverage(published, house, senate, year) {
  const report = {checkedSessionYear: published.year, currentSessionYear: year, changedChambers: []};
  let regressed = false;
  for (const [chamber, current] of Object.entries({house, senate})) {
    const old = published[chamber];
    report[chamber] = {...current, published: old.imported, checkedAtPublication: old.checked_at};
    if (current.indexed < old.indexed || current.highest < old.highest) regressed = true;
    if (current.indexed !== old.indexed || current.highest !== old.highest || old.missing > 0) {
      report.changedChambers.push(chamber);
    }
  }
  if (regressed) report.status = "index-regressed";
  else if (report.changedChambers.length) report.status = "update-available";
  else if (!house.indexed && !senate.indexed) report.status = "awaiting-first-vote";
  else report.status = "up-to-date";
  return report;
}

export async function checkCoverage(published, year, readIndex) {
  if (year > lastSupportedYear || year < published.year || year > published.year + 1) {
    return {status: "rollover-required", checkedSessionYear: published.year, currentSessionYear: year};
  }
  // Finish any late outgoing rolls before the incremental exporter advances.
  for (let target = published.year; target <= year; target++) {
    const baseline = target === published.year ? published : emptySession(target);
    const house = await readIndex("house", target, baseline.house.indexed === 0);
    const senate = await readIndex("senate", target, baseline.senate.indexed === 0);
    const report = compareCoverage(baseline, house, senate, year);
    if (target === year || report.status !== "up-to-date") return report;
  }
}
