import {partyColors} from "./majority.mjs";
const pending = new Map();
function cachedHistory(url, load) {
  if (pending.has(url)) return pending.get(url);
  const request = load().catch(error => {
    if (pending.get(url) === request) pending.delete(url);
    throw error;
  });
  if (pending.size >= 32) pending.delete(pending.keys().next().value);
  pending.set(url, request);
  return request;
}

function fetchHistory(url) {
  return cachedHistory(url, async () => {
    const response = await fetch(url);
    if (!response.ok) throw Error("Historical data unavailable");
    return response.json();
  });
}

function memberBucket(memberId) {
  let bucket = 0;
  for (const character of memberId) {
    bucket = (31 * bucket + character.charCodeAt(0)) % 128;
  }
  return bucket;
}

export async function historyData(chamber, types, memberId, topic) {
  if (document.documentElement.dataset.static === "1") {
    if (topic) {
      const {topicHistory} = await import("/topic-worker-client.mjs");
      return topicHistory(chamber, types, memberId, topic);
    }
    const directory = "/data/history/" + chamber + "/" + types;
    const [totals, members] = await Promise.all([
      fetchHistory(directory + "/totals.json"),
      memberId && /^[A-Za-z0-9_-]+$/.test(memberId)
        ? fetchHistory(directory + "/members/" + memberBucket(memberId) + ".json")
        : {},
    ]);
    const career = Object.hasOwn(members, memberId) ? members[memberId] : {};
    return totals.map(row => ({
      ...row,
      members: Object.hasOwn(career, row.congress) ? [career[row.congress]] : [],
    }));
  }
  const query = new URLSearchParams({chamber, types, member:memberId || ""});
  if (topic) query.set("topic", topic);
  return fetchHistory("/archive/spectrum/history.json?" + query);
}

function add(parent, tag, text, cls) {
  const child = document.createElement(tag);
  child.textContent = text;
  if (cls) child.className = cls;
  parent.append(child);
  return child;
}

const startYear = congress => 1789 + 2 * (congress - 1);

// A new session can have an index before either chamber casts its first vote.
// A single published roll enables both the populated and sparse chamber maps.
export function coverageEnd(sessions, fallbackYear = 2026) {
  let year = fallbackYear;
  for (const row of sessions) {
    if (Number.isInteger(row.year) && row.year > year && row.year <= 2028 && row.imported > 0) {
      year = row.year;
    }
  }
  return {year, congress: Math.floor((year - 1789) / 2) + 1};
}

export function periodYears(congress) {
  const start = startYear(congress);
  return start + "–" + (start + (congress < 74 ? 2 : 1));
}

// Use Congress numbers for horizontal spacing. A missing comparison breaks
// the line, even if the same member returns to office in a later Congress.
export function linePath(rows, x, y) {
  let path = "";
  let last;
  for (const row of rows) {
    if (row.value == null) continue;
    path += (last === row.congress - 1 ? "L" : "M") + x(row.congress) + "," + y(row.value);
    last = row.congress;
  }
  return path;
}

function chart(parent, rows, congress, activate, asPercent) {
  const label = parent.querySelector("h2:last-of-type")?.textContent;
  if (!rows.some(row => row.value != null)) {
    add(parent, "p", asPercent ? "No comparable votes for this member with these filters." : "No qualifying roll calls in this chamber for the selected vote types.", "note");
    return;
  }
  const first = rows[0].congress;
  const last = rows.at(-1).congress;
  const peak = Math.max(...rows.map(row => row.value ?? 0));
  const step = asPercent ? 0.25 : Math.max(1, Math.ceil(peak / 4));
  const x = c => first === last ? 50 : 100 * (c - first) / (last - first);
  const y = value => 100 - 25 * value / step;
  const fmt = v => asPercent ? (100 * v).toFixed(1) + "%" : v.toFixed(2);
  const frame = add(parent, "div", "", "history-line");
  const plot = add(frame, "div", "", "history-plot");
  const readout = add(frame, "p", "", "history-readout");
  const title = asPercent ? parent.querySelector("h3:last-of-type").textContent : label;
  plot.setAttribute("role", "slider");
  plot.setAttribute("aria-label", title);
  plot.setAttribute("aria-valuemin", first);
  plot.setAttribute("aria-valuemax", last);
  plot.tabIndex = 0;
  for (let i = 0; i <= 4; i++) {
    const tick = add(plot, "span", asPercent ? i * 25 + "%" : String(i * step), "history-grid");
    tick.style.top = y(i * step) + "%";
  }
  const labels = Math.min(last - first, 8);
  for (let i = 0; i <= labels; i++) {
    const c = first + Math.round((last - first) * i / (labels || 1));
    const tick = add(plot, "span", startYear(c), "history-year");
    tick.style.left = x(c) + "%";
    if (i > 0 && i < labels && (labels < 5 || i % 2)) tick.classList.add("minor");
  }
  const ns = "http://www.w3.org/2000/svg";
  const svg = document.createElementNS(ns, "svg");
  svg.setAttribute("viewBox", "0 0 100 100");
  svg.setAttribute("preserveAspectRatio", "none");
  svg.setAttribute("aria-hidden", "true");
  const line = document.createElementNS(ns, "path");
  line.setAttribute("d", linePath(rows, x, y));
  line.setAttribute("vector-effect", "non-scaling-stroke");
  svg.append(line);
  plot.append(svg);
  const points = new Map();
  for (const row of rows) {
    if (row.value == null) continue;
    const point = add(plot, "span", "", "history-point");
    point.style.left = x(row.congress) + "%";
    point.style.top = y(row.value) + "%";
    point.style.background = ({D:"#245fb1", R:"#ac482b", I:"#136953"})[row.party] ?? partyColors.get(row.party) ?? "var(--teal)";
    points.set(row.congress, point);
  }
  const guide = add(plot, "span", "", "history-guide");
  let current, preview;
  function show(c) {
    points.get(preview)?.classList.remove("preview");
    preview = c;
    const row = rows.find(r => r.congress === c);
    guide.hidden = !row;
    if (!row) {
      plot.setAttribute("aria-valuenow", Math.max(first, Math.min(last, c)));
      readout.textContent = "This Congress falls outside the member’s service in this chamber.";
      plot.setAttribute("aria-valuetext", readout.textContent);
      return;
    }
    guide.style.left = x(c) + "%";
    points.get(c)?.classList.add("preview");
    const detail = periodYears(c) + " · " +
      (row.value == null ? (asPercent ? "No comparison available" : "No qualifying roll calls") : fmt(row.value) + " " + row.detail);
    readout.textContent = detail;
    plot.setAttribute("aria-valuenow", c);
    plot.setAttribute("aria-valuetext", detail);
  }
  frame.setPeriod = c => {
    points.get(current)?.classList.remove("current");
    current = c;
    points.get(c)?.classList.add("current");
    show(c);
  };
  const atPointer = event => {
    const box = plot.getBoundingClientRect();
    const fraction = Math.min(1, Math.max(0, (event.clientX - box.left) / box.width));
    return first + Math.round(fraction * (last - first));
  };
  plot.onpointermove = event => show(atPointer(event));
  plot.onpointerleave = plot.onblur = () => show(current);
  plot.onclick = event => activate(atPointer(event));
  plot.onkeydown = event => {
    const c = Math.max(first, Math.min(last, preview));
    const target = {ArrowRight:c+1, ArrowUp:c+1, ArrowLeft:c-1, ArrowDown:c-1,
      Home:first, End:last, Enter:c, " ":c}[event.key];
    if (target == null) return;
    event.preventDefault();
    if (event.key === "Enter" || event.key === " ") activate(c);
    else show(Math.max(first, Math.min(last, target)));
  };
  frame.setPeriod(congress);
}

function disagreementRows(periods, selected, majority, opposedKey, sharedKey) {
  return periods.map(({congress}, i) => {
    const member = selected[i];
    const shared = member?.[sharedKey];
    const opposed = member?.[opposedKey];
    return {
      congress,
      value: shared ? opposed / shared : null,
      detail: shared ? `· ${member.party} · ${opposed} of ${shared} votes against ${majority}` : "No comparison available",
      party: member?.party,
    };
  });
}

export async function showHistory(container, congress, memberId, navigate, chamber = "house", types = "passage", sample = "Passage", topic = "") {
  const chamberName = chamber === "senate" ? "Senate" : "House";
  const previous = container.firstElementChild;
  if (previous?.dataset.chamber === chamber && previous.dataset.types === types && previous.dataset.topic === topic
      && previous.dataset.member === (memberId || "")) {
    previous.dataset.period = congress;
    for (const line of previous.querySelectorAll(".history-line")) line.setPeriod(congress);
    return;
  }
  container.replaceChildren();
  const panel = add(container, "section", "", "history-panel");
  panel.dataset.chamber = chamber;
  panel.dataset.types = types;
  panel.dataset.topic = topic;
  panel.dataset.member = memberId || "";
  panel.dataset.period = congress;
  const loading = add(panel, "p", `Comparing ${chamberName} votes across Congresses… · ${sample}`, "note");
  const isCurrent = () => panel.isConnected && container.firstElementChild === panel;
  let periods;
  try {
    periods = await historyData(chamber, types, memberId, topic);
    const last = Number(document.documentElement.dataset.last);
    if (last) periods = periods.filter(row => row.congress <= last);
  } catch (error) {
    if (isCurrent()) throw error;
    return;
  }
  if (!isCurrent()) return;
  congress = Number(panel.dataset.period);
  loading.remove();
  const activate = c => navigate(c, memberId);
  if (topic) add(panel, "p", "Topic history starts in 2001. Congressional subject terms changed in 2009, so gaps can reflect changes in indexing.", "note");
  if (memberId) {
    const career = periods.filter(p => p.members.length);
    const terms = periods.filter(p => p.congress >= career[0]?.congress && p.congress <= career.at(-1)?.congress);
    const selected = terms.map(p => p.members[0]);
    const name = selected.at(-1)?.name;
    if (name) {
      add(panel, "small", `Member history · ${name} · ${sample}`);
      add(panel, "h2", "How often did this member vote against the majority?");
      add(panel, "p", "Each point shows one Congress. A higher point means this member more often voted yes when most others voted no, or no when most others voted yes.");
      add(panel, "p", "We count only yes and no votes on the selected roll calls. We leave this member out of the tally and skip ties. Gaps show where there were no votes to compare. Select a point to open that Congress.", "note");
      add(panel, "h3", `Compared with the whole ${chamberName}`);
      add(panel, "p", `We count everyone else who voted on each roll call, across all parties. A point at 20% means this member went against the ${chamberName} majority on 1 in 5 votes.`, "note");
      chart(panel, disagreementRows(terms, selected, `the ${chamberName} majority`, "opposed", "shared"), congress, activate, true);
      add(panel, "h3", "Compared with their own party");
      add(panel, "p", "Here we count only others in the member’s party on the day of the vote. Independent votes have no party comparison.", "note");
      chart(panel, disagreementRows(terms, selected, "their party’s majority", "party_opposed", "party_shared"), congress, activate, true);
    }
  }
  add(panel, "small", `${chamberName} history · ${sample}`);
  add(panel, "h2", `How many different ways did the ${chamberName} split?`);
  add(panel, "p", "Imagine the same two groups voting against each other on nearly every vote. That’s one strong pattern, so the line stays low. When members team up with different people on different votes, more patterns matter and the line rises.");
  add(panel, "p", "Each year marks the start of a two-year Congress. Move along the line to see the numbers, or select a point to open that Congress. Use the arrow keys to explore and Enter to open a Congress.", "note");
  chart(panel, periods.map(({congress, rolls, dimensions, fitted}) => ({
    congress, value:dimensions, detail:"effective voting patterns · " + rolls + (rolls === 1 ? " roll call · " : " roll calls · ") + fitted + (fitted === 1 ? " member" : " members")
  })), congress, activate, false);
  const passageNote = types.split(",").includes("passage")
    ? "From 2001 on, we use the last passage vote on each bill. Other roll calls count separately. "
    : "";
  add(panel, "p", passageNote + "Gaps mean no votes qualified. A small number of votes can make a Congress harder to compare.", "note");
  const method = add(panel, "details", "");
  add(method, "summary", "What does the height of the line mean?");
  add(method, "p", "The number gives more weight to patterns that explain more of the differences in how members voted. If two patterns each explain half, the score is 2. If one explains 90% and the other 10%, the score falls to about 1.2.", "note");
  add(method, "p", "This measure is called the effective number of dimensions. We square each pattern’s share of the variation, add those squares, then divide 1 by the total. We use every pattern, including those beyond the two shown on the graph.", "note");
  add(method, "p", "The score can change as different members take office or the agenda changes. The latest Congress includes only votes in the archive so far.", "note");
  add(method, "p", "The graph’s axes can change direction from one Congress to the next. To follow one member over time, select their dot and compare how often they voted against the majority in each Congress.", "note");
}
