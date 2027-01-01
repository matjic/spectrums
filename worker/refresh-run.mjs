import {
  checkCoverage, coverageUrl, currentSessionYear, houseIndexUrl, parseHouseIndex,
  sessionCoverage,
} from "./refresh-coverage.mjs";
import {senateSource} from "./senate-source.mjs";

const retry = {retries: {limit: 4, delay: "20 seconds", backoff: "exponential"}, timeout: "1 minute"};

async function source(url, allowMissing = false) {
  const response = await fetch(url, {cache: "no-store", signal: AbortSignal.timeout(40_000)});
  if (allowMissing && response.status === 404) return null;
  if (!response.ok) throw new Error(`HTTP ${response.status} from ${url}`);
  return response;
}

export async function runRefresh(event, step, env) {
  if (event.payload?.rebuildTallies === true) {
    if (env.PUBLISH_AUTOMATICALLY !== "true" || event.payload.rehearse !== undefined) {
      throw new Error("Tally rebuild requires enabled publication and no rehearsal");
    }
    return runRelease(event, step, env, {checkedSessionYear: 2026}, ["rebuild-tallies"], false);
  }
  const year = currentSessionYear(event.timestamp);
  const published = await step.do("read published coverage", retry, async () =>
    sessionCoverage(await (await source(coverageUrl)).json()));
  const report = await checkCoverage(published, year, (chamber, target, allowEmpty) =>
    step.do(`check ${chamber} index ${target}`, retry, async () => {
      if (chamber === "senate") return senateSource(target, allowEmpty);
      const url = houseIndexUrl(target);
      const response = await source(url, allowEmpty);
      const counts = response ? parseHouseIndex(await response.text(), target, allowEmpty) : {indexed: 0, highest: 0};
      return {...counts, source: url};
    }));
  console.log(JSON.stringify(report));
  const rehearsedChamber = event.payload?.rehearse;
  const rehearsal = rehearsedChamber !== undefined;
  if (rehearsal && !["house", "senate"].includes(rehearsedChamber)) {
    throw new Error("Expected a House or Senate rehearsal");
  }
  if (report.status === "index-regressed" || report.status === "rollover-required") return report;
  if (!rehearsal && (report.status !== "update-available" || env.PUBLISH_AUTOMATICALLY !== "true")) {
    return report;
  }
  if (rehearsal && !report[rehearsedChamber].indexed) return {...report, status: "awaiting-first-vote"};
  const chambers = rehearsal ? [rehearsedChamber] : report.changedChambers;
  return runRelease(event, step, env, report, chambers, rehearsal);
}

async function runRelease(event, step, env, report, chambers, rehearsal) {
  const release = "update-" + event.instanceId.toLowerCase().replace(/[^a-z0-9-]/g, "-");
  const container = env.RELEASE_CONTAINER.getByName("release");
  await step.do("start incremental release", retry,
    () => container.startRelease(release, report.checkedSessionYear, chambers, rehearsal));
  for (let poll = 1; poll <= 92; poll++) {
    const result = await step.do(`inspect incremental release ${poll}`, retry,
      () => container.inspectRelease(release));
    if (result.status === "failed" || result.status === "timed-out") {
      throw new Error(result.message ?? "Incremental release did not complete");
    }
    if (result.status !== "building") return {...report, ...result};
    await step.sleep(`wait for incremental release ${poll}`, "30 seconds");
  }
  throw new Error("Incremental release timed out");
}
