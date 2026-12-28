import {normalizeTopicSelection} from "./topic-selection.mjs";

let worker;
let sequence = 0;
const pending = new Map();

function getWorker() {
  if (worker) return worker;
  worker = new Worker(new URL("./topic-worker.mjs", import.meta.url), {type: "module"});
  worker.onmessage = ({data: {id, result, error, cancelled}}) => {
    const request = pending.get(id);
    if (!request) return;
    pending.delete(id);
    if (cancelled) request.reject(new DOMException("Topic request superseded", "AbortError"));
    else if (error) request.reject(Error(error));
    else request.resolve(result);
  };
  worker.onerror = () => {
    worker.terminate();
    worker = undefined;
    for (const {reject} of pending.values()) reject(Error("Topic worker unavailable"));
    pending.clear();
  };
  return worker;
}

function run(kind, chamber, types, topic, options) {
  return new Promise((resolve, reject) => {
    const target = getWorker();
    const id = ++sequence;
    pending.set(id, {resolve, reject});
    try {
      target.postMessage({id, kind, chamber, types, topic, ...options});
    } catch (error) {
      pending.delete(id);
      reject(error);
    }
  });
}

export function cancelTopicWork() {
  currentSnapshot++;
  currentHistory++;
  worker?.postMessage({kind: "cancel"});
}

let presets;
async function loadPresets() {
  try {
    const response = await fetch("/data/topics/presets.json");
    if (!response.ok) return new Map();
    const {presets} = await response.json();
    return new Map(presets.map(entry => [
      JSON.stringify(normalizeTopicSelection(entry.chamber, entry.types, entry.topic)), entry,
    ]));
  } catch {
    return new Map();
  }
}

async function published(chamber, types, topic, selectPath, priority = "auto") {
  presets ??= loadPresets();
  const key = JSON.stringify(normalizeTopicSelection(chamber, types, topic));
  const path = selectPath((await presets).get(key));
  if (!path) return;
  try {
    const response = await fetch(path, {priority});
    if (response.ok) return await response.json();
  } catch {
    // A missing preset can be computed from the archived vote data.
  }
}

// Speculation must never start a new worker fit or supersede a visible map.
export function prefetchPreset(chamber, types, period, mode, topic) {
  return published(chamber, types, topic, entry => entry?.maps?.[period]?.[mode], "low");
}

let currentSnapshot = 0;
let currentHistory = 0;
function checkCurrent(id, current) {
  if (id !== current) throw new DOMException("Topic request superseded", "AbortError");
}

export async function topicSnapshot(chamber, types, period, mode, topic) {
  const id = ++currentSnapshot;
  const result = await published(chamber, types, topic, entry => entry?.maps?.[period]?.[mode]);
  checkCurrent(id, currentSnapshot);
  return result ?? run("snapshot", chamber, types, topic, {period, mode});
}

export async function topicHistory(chamber, types, memberId, topic) {
  const id = ++currentHistory;
  const result = await published(chamber, types, topic, entry => entry?.history);
  checkCurrent(id, currentHistory);
  if (result) return result.map(row => ({
    ...row, members: row.members.filter(member => member.id === memberId),
  }));
  const through = Number(document.documentElement.dataset.last);
  return run("history", chamber, types, topic, {memberId, through});
}
