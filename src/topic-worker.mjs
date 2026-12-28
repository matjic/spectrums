import {fitTopicAxes, voteColumns, splitStability} from "./topic-fit.mjs";
import {topicMetrics} from "./topic-metrics.mjs";
import {orientationIdentity, nextOrientation, renderTopicSnapshot} from "./topic-orientation.mjs";
import {prepareTopicData, normalizeTopicSelection} from "./topic-selection.mjs";

const first = 107, last = 120, anchor = 118;
const sources = new Map();
const prepared = new Map();
const fits = new Map();
const histories = new Map();
const stabilities = new Map();

function memo(cache, limit, key, build) {
  if (cache.has(key)) {
    const existing = cache.get(key);
    cache.delete(key);
    cache.set(key, existing);
    return existing;
  }
  const entry = build();
  cache.set(key, entry);
  if (cache.size > limit) cache.delete(cache.keys().next().value);
  return entry;
}

function source(chamber, period) {
  const key = `${chamber}/${period}`;
  return memo(sources, 4, key, async () => {
    try {
      const response = await fetch(`/data/topics/${key}.json`);
      if (!response.ok) throw Error("Topic votes unavailable");
      return await response.json();
    } catch (error) {
      sources.delete(key);
      throw error;
    }
  });
}

const cancelled = Symbol("cancelled");
const pause = () => new Promise(resolve => setTimeout(resolve, 0));
let activeSnapshot, activeHistory;

function check(job) {
  if (job.cancelled) throw cancelled;
}

async function checkpoint(job) {
  await pause();
  // Yield between Congresses so active map work can precede history.
  while (!job.cancelled && job.kind === "history" && activeSnapshot) {
    await activeSnapshot.finished.catch(() => {});
  }
  check(job);
}

async function dataFor(job, period) {
  const key = job.key + "/" + period;
  await checkpoint(job);
  if (!prepared.has(key)) {
    const raw = await source(job.selection.chamber, period);
    await checkpoint(job);
    return memo(prepared, 16, key, () => prepareTopicData(raw, job.selection));
  }
  return memo(prepared, 16, key);
}

async function fitFor(job, period) {
  const data = await dataFor(job, period);
  const raw = memo(fits, 16, job.key + "/" + period, () => ({
    components: fitTopicAxes(data).components,
  }));
  return {data, fit: raw};
}

async function snapshot(job) {
  const {period, mode, selection} = job;
  if (!Number.isInteger(period) || period < first || period > last) throw Error("Unknown topic period");
  if (!["raw", "sign", "aligned"].includes(mode)) throw Error("Unknown spectrum orientation");
  const target = await fitFor(job, period);
  let orientation = orientationIdentity(mode);
  if (target.fit.components.length && mode !== "raw" && period !== anchor) {
    const step = Math.sign(period - anchor);
    let previous = await fitFor(job, anchor);
    for (let next = anchor + step; ; next += step) {
      const current = next === period ? target : await fitFor(job, next);
      orientation = nextOrientation(orientation, next - step, previous.data, previous.fit, current.data, current.fit);
      if (next === period) break;
      previous = current;
    }
  }
  await checkpoint(job);
  let stability = [null, null];
  if (target.fit.components.length && mode !== "aligned") {
    const key = job.key + "/" + period;
    if (!stabilities.has(key)) {
      const {bills} = target.data;
      const value = await splitStability(bills, voteColumns(bills), () => checkpoint(job));
      memo(stabilities, 32, key, () => value);
    }
    stability = memo(stabilities, 32, key);
  }
  check(job);
  return renderTopicSnapshot(target.data, {...target.fit, stability}, orientation, period, selection.chamber, selection.topic);
}

async function history(job) {
  const rows = [];
  const through = job.through ?? 119;
  if (!Number.isInteger(through) || through < first || through > last) throw Error("Unknown history range");
  for (let congress = first; congress <= through; congress++) {
    const key = job.key + "/" + congress;
    if (!histories.has(key)) {
      const data = await dataFor(job, congress);
      memo(histories, 40, key, () => ({...topicMetrics(data), congress}));
    } else {
      await checkpoint(job);
    }
    const row = memo(histories, 40, key);
    rows.push({...row, members: row.members.filter(member => member.id === job.memberId)});
  }
  return rows;
}

function cancel(job) {
  if (job) job.cancelled = true;
}

async function receive(message, send) {
  const {id, kind, chamber, types, topic} = message;
  if (kind === "cancel") {
    cancel(activeSnapshot);
    cancel(activeHistory);
    return;
  }
  let job;
  try {
    const selection = normalizeTopicSelection(chamber, types, topic);
    const key = JSON.stringify(selection);
    job = {...message, key, selection};
    if (kind === "snapshot") {
      cancel(activeSnapshot);
      if (activeHistory?.key !== key) cancel(activeHistory);
      activeSnapshot = job;
      job.finished = snapshot(job);
    } else if (kind === "history") {
      cancel(activeHistory);
      activeHistory = job;
      job.finished = history(job);
    } else {
      throw Error("Unknown topic request");
    }
    const result = await job.finished;
    check(job);
    send({id, result});
  } catch (error) {
    if (error === cancelled) send({id, cancelled: true});
    else send({id, error: error.message});
  } finally {
    if (job && activeSnapshot === job) activeSnapshot = undefined;
    if (job && activeHistory === job) activeHistory = undefined;
  }
}

if (typeof self !== "undefined") {
  self.onmessage = ({data}) => receive(data, message => self.postMessage(message));
}
