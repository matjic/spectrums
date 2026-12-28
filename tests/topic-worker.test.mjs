import test from "node:test";
import assert from "node:assert/strict";
import {normalizeTopicSelection, prepareTopicData} from "../src/topic-selection.mjs";

const topic = JSON.stringify({area: " HEALTH ", subjects: ["One, Two", "three", "THREE"], all: true});
const bill = (version_id, kind, area, subjects) => ({
  id: String(version_id), version_id, kind, area, subjects,
});
const source = {
  bills: [
    bill(1, "passage", "Health", ["One, two", "Three"]),
    bill(2, "passage", "Health", ["One, two", "Three"]),
    bill(3, "amendment", "Health", ["One, two", "Three"]),
    bill(4, "passage", "Health", ["One, two"]),
    bill(5, "passage", "Law", ["One, two", "Three"]),
  ],
  people: [
    {id: "B", metadata: [["B", "TX", "R"]], casts: [[1, 0, "Nay"], [2, 0, "Aye"]]},
    {id: "A", metadata: [["Old name", "CA", "D"], ["New name", "OR", "I"]],
      casts: [[1, 0, "Yea"], [2, 1, "Present"], [4, 0, "No"]]},
    {id: "C", metadata: [["C", "TX", "R"]], casts: [[2, 0, "Yea"]]},
    {id: "Placeholder", metadata: [["Placeholder", "TX", ""]], casts: [[2, 0, "Present"]]},
  ],
  roster: [{id: "D", name: "D", state: "MN", party: "Democratic"}],
  congress_rolls: 5,
  congress_votes: {A: 2},
};

test("reconstructs the Rust vote sample and roster before fitting", () => {
  const selection = normalizeTopicSelection("house", "passage", topic);
  assert.deepEqual(selection.topic, {area: "health", subjects: ["one, two", "three"], all: true});
  const data = prepareTopicData(source, selection);
  assert.deepEqual(data.original, [2, 4]);
  assert.equal(data.available.passage, 2);
  assert.equal(data.available.amendment, 1);
  assert.deepEqual(data.people, [
    {id: "A", name: "Old name", state: "CA", party: "I"},
    {id: "B", name: "B", state: "TX", party: "R"},
  ]);
  assert.deepEqual(data.extra.map(({id, party}) => [id, party]), [["C", "R"], ["D", "D"]]);
  assert.equal(data.bills.length, 1);
  assert.deepEqual([...data.bills[0].choices], [1, -1]);
  assert.deepEqual([...data.bills[0].parties], [-1, 1]);
  assert.equal(data.congress_votes.get("A"), 2);
});

test("serves sparse snapshots and member history from period assets", async () => {
  const previousFetch = globalThis.fetch;
  const messages = [];
  const downloads = [];
  globalThis.self = {postMessage: message => messages.push(message)};
  globalThis.fetch = async path => {
    downloads.push(path);
    return {ok: true, json: async () => source};
  };
  try {
    await import("../src/topic-worker.mjs");
    const send = (id, kind, options) => self.onmessage({
      data: {id, kind, chamber: "house", types: "passage", topic, ...options},
    });
    const older = send(1, "snapshot", {period: 117, mode: "aligned"});
    const newer = send(2, "snapshot", {period: 118, mode: "aligned"});
    const history = send(3, "history", {memberId: "A"});
    await Promise.all([older, newer, history]);
    assert.deepEqual(messages.map(({id}) => id), [1, 2, 3]);
    assert.equal(messages[0].cancelled, true);
    assert.deepEqual(messages[1].result.axes, []);
    assert.equal(messages[1].result.rolls, 1);
    assert.equal(messages[1].result.included.length, 1);
    assert.equal(messages[2].result.length, 13);
    assert.equal(downloads.some(path => path.endsWith("120.json")), false);
    await send(4, "snapshot", {period: 120, mode: "aligned"});
    assert.deepEqual(messages[3].result.axes, []);
    assert.equal(messages[3].result.rolls, 1);
    await send(5, "history", {memberId: "A", through: 120});
    assert.equal(messages[4].result.length, 14);
    assert.equal(messages[4].result.at(-1).congress, 120);
    assert.equal(downloads.filter(path => path.endsWith("120.json")).length, 1);
    assert.equal(messages[2].result[0].members[0].opposed, 1);
    assert.deepEqual(downloads.slice(0, 2), ["/data/topics/house/118.json", "/data/topics/house/107.json"]);
    assert.equal(downloads.filter(path => path.endsWith("118.json")).length, 1);
  } finally {
    globalThis.fetch = previousFetch;
    delete globalThis.self;
  }
});

test("published topic results bypass the worker and share normalized keys", async () => {
  const previousFetch = globalThis.fetch;
  const previousWorker = globalThis.Worker;
  const canonical = JSON.stringify({area: "health", subjects: ["three", "one, two"], all: true});
  const requests = [];
  const assets = {
    "/data/topics/presets.json": {presets: [{
      chamber: "senate", types: "amendment,passage", topic: canonical,
      maps: {118: {sign: "/published-map"}},
      history: "/published-history",
    }]},
    "/published-map": {rolls: 10},
    "/published-history": [{congress: 118, rolls: 10, members: [{id: "A"}, {id: "B"}]}],
  };
  globalThis.fetch = async url => {
    requests.push(url);
    return {ok: Object.hasOwn(assets, url), json: async () => assets[url]};
  };
  globalThis.Worker = class {
    postMessage({id}) {
      this.onmessage({data: {id, result: {rolls: 1}}});
    }
  };
  try {
    const {topicSnapshot, topicHistory} = await import("../src/topic-worker-client.mjs");
    const [map, history] = await Promise.all([
      topicSnapshot("senate", "passage,amendment", 118, "sign", topic),
      topicHistory("senate", "passage,amendment", "B", topic),
    ]);
    assert.deepEqual(map, {rolls: 10});
    assert.deepEqual(history, [{congress: 118, rolls: 10, members: [{id: "B"}]}]);
    assert.deepEqual(requests, ["/data/topics/presets.json", "/published-map", "/published-history"]);
    assert.deepEqual(await topicSnapshot("house", "passage", 118, "sign", topic), {rolls: 1});
  } finally {
    globalThis.fetch = previousFetch;
    globalThis.Worker = previousWorker;
  }
});

test("packed votes preserve the same samples and party switches as raw casts", () => {
  const packed = structuredClone(source);
  for (const [i, codes] of ["CB...", "BD.C.", ".B...", ".A..."].entries()) {
    packed.people[i].votes = codes;
    delete packed.people[i].casts;
  }
  const selection = normalizeTopicSelection("house", "passage", topic);
  assert.deepEqual(prepareTopicData(packed, selection), prepareTopicData(source, selection));
});
