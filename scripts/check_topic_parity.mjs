// Run against a populated serve-db started with SPECTRUM_EXPORT=1.
// node scripts/check_topic_parity.mjs http://127.0.0.1:3000
import assert from "node:assert/strict";
import {readFile} from "node:fs/promises";
import {webcrypto} from "node:crypto";

const base = new URL(process.argv[2] ?? "http://127.0.0.1:3000");
const fetchHttp = globalThis.fetch;
if (!globalThis.crypto) globalThis.crypto = webcrypto;

function apiUrl(path, params) {
  const url = new URL(path, base);
  url.search = new URLSearchParams(params);
  return url;
}

async function read(path, params) {
  const url = apiUrl(path, params);
  const response = await fetchHttp(url);
  assert.ok(response.ok, `HTTP ${response.status} for ${url}`);
  return response.json();
}

// Provide the worker with the same JSON that the static exporter writes.
globalThis.fetch = async path => {
  const match = /^\/data\/topics\/(house|senate)\/(\d+)\.json$/.exec(path);
  assert.ok(match, `Unexpected topic worker request ${path}`);
  const [, chamber, congress] = match;
  if (process.argv[3]) return new Response(await readFile(process.argv[3] + path));
  const url = apiUrl("/archive/spectrum/topic-data.json", {chamber, congress});
  const response = await fetchHttp(url);
  assert.ok(response.ok, `HTTP ${response.status} for ${url}. Start serve-db with SPECTRUM_EXPORT=1.`);
  return response;
};
globalThis.self = {};
await import("../src/topic-worker.mjs");

let sequence = 0;
function calculate(message) {
  return new Promise((resolve, reject) => {
    const id = ++sequence;
    self.postMessage = reply => {
      assert.equal(reply.id, id);
      if (reply.error || reply.cancelled) reject(Error(reply.error ?? "Topic request cancelled"));
      else resolve(reply.result);
    };
    self.onmessage({data: {...message, id}}).catch(reject);
  });
}

const tolerance = 1e-6;
const floatingPointField = /\.(?:x|y|variance|weight|stability|dimensions|fit|r|democratic_share)$|\.(?:matrix|party_shares)(?:\[|\.)/;

function compare(actual, expected, path) {
  if (typeof expected === "number" && floatingPointField.test(path)) {
    assert.ok(Number.isFinite(actual) && Math.abs(actual - expected) <= tolerance * Math.max(1, Math.abs(expected)),
      `${path}: expected ${expected}, received ${actual}`);
  } else if (Array.isArray(expected)) {
    assert.ok(Array.isArray(actual), `${path} must be an array`);
    assert.equal(actual.length, expected.length, `${path}.length`);
    expected.forEach((value, index) => compare(actual[index], value, `${path}[${index}]`));
  } else if (expected && typeof expected === "object") {
    assert.ok(actual && typeof actual === "object", `${path} must be an object`);
    assert.deepEqual(Object.keys(actual).sort(), Object.keys(expected).sort(), `${path} keys`);
    for (const [key, value] of Object.entries(expected)) compare(actual[key], value, `${path}.${key}`);
  } else {
    assert.equal(actual, expected, path);
  }
}

function ordered(rows, key) {
  return [...rows].sort((left, right) => String(left[key]).localeCompare(String(right[key])));
}

const scenarios = [
  {chamber: "house", congress: 118, types: "passage", mode: "raw",
    topic: {area: "Government Operations and Politics", subjects: [], all: false}},
  {chamber: "senate", congress: 119, types: "passage,amendment", mode: "aligned",
    topic: {area: "Economics and Public Finance", subjects: [], all: false}},
];

for (const {chamber, congress, types, mode, topic: filter} of scenarios) {
  const topic = JSON.stringify(filter);
  const selection = {chamber, types, topic};
  const label = `${chamber} ${congress} ${mode} (${filter.area})`;
  const [actual, expected] = await Promise.all([
    calculate({kind: "snapshot", period: congress, mode, ...selection}),
    read("/archive/spectrum.json", {...selection, congress, mode}),
  ]);
  assert.equal(expected.axes.length, 2, `${label} requires two fitted axes`);
  assert.ok(expected.members.some(member => Number.isFinite(member.x) && Number.isFinite(member.y)),
    `${label} requires fitted member coordinates`);
  for (const axis of expected.axes) {
    assert.ok(axis.variance > 0 && axis.positive.length && axis.negative.length,
      `${label} requires positive and negative axis evidence`);
  }
  if (mode === "aligned") {
    assert.ok(expected.alignment.shared > 0 && Number.isFinite(expected.alignment.fit),
      `${label} requires a fitted alignment`);
    compare(actual.alignment, expected.alignment, `${label}.alignment`);
  }
  for (const key of ["rolls", "available", "fitted", "excluded", "members_excluded",
    "congress_rolls", "axes", "vice_presidents"]) {
    compare(actual[key], expected[key], `${label}.${key}`);
  }
  compare(ordered(actual.members, "id"), ordered(expected.members, "id"), `${label}.members`);
  compare(ordered(actual.included, "url"), ordered(expected.included, "url"), `${label}.included`);

  const member = expected.members.reduce((best, row) =>
    row.shared > best.shared ? row : best).id;
  const [actualHistory, expectedHistory] = await Promise.all([
    calculate({kind: "history", through: 120, memberId: member, ...selection}),
    read("/archive/spectrum/history.json", {...selection, member}),
  ]);
  assert.equal(expectedHistory.length, 14, `${label} requires all modern Congresses`);
  assert.ok(expectedHistory.some(row => row.members.some(member => member.shared > 0)),
    `${label} requires nonempty member history`);
  compare(actualHistory, expectedHistory, `${label}.history[${member}]`);
  console.log(`Matched ${label} with ${expected.rolls} rolls, ${expected.fitted} fitted members, and 14 history periods`);
}
