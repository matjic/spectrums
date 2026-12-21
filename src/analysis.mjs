function add(parent, tag, content, className) {
  const element = document.createElement(tag);
  if (content !== undefined) element.textContent = content;
  if (className) element.className = className;
  parent.append(element);
  return element;
}

function field(parent, name, tag) {
  const label = add(parent, "label");
  add(label, "span", name);
  return add(label, tag);
}

function option(select, value, title = value) {
  const element = add(select, "option", title);
  element.value = value;
}

function metric(row, name, numerator, denominator, tone) {
  const cell = add(row, "td", undefined, "analysis-metric");
  add(cell, "span", name, "analysis-mobile-label").setAttribute("aria-hidden", "true");
  if (!denominator) {
    add(cell, "span", "No comparable votes", "analysis-empty");
    return;
  }
  const rate = 100 * numerator / denominator;
  const values = add(cell, "div", undefined, "analysis-values");
  add(values, "b", rate.toFixed(1) + "%");
  add(values, "span", numerator.toLocaleString() + " / " + denominator.toLocaleString());
  const track = add(cell, "div", undefined, "analysis-track");
  track.setAttribute("aria-hidden", "true");
  const bar = add(track, "div", undefined, "analysis-bar " + tone);
  bar.style.width = rate + "%";
}

export function compareAnnualVotes(years, peerYears) {
  const peerRolls = new Map();
  for (const year of peerYears) {
    let choices = peerRolls.get(year.chamber);
    if (!choices) {
      choices = {sourceId: year.source_id, rolls: new Map()};
      peerRolls.set(year.chamber, choices);
    }
    for (const roll of year.yes_rolls) choices.rolls.set(roll, true);
    for (const roll of year.no_rolls) choices.rolls.set(roll, false);
  }
  return years.map(year => {
    let shared = 0;
    let agree = 0;
    const choices = peerRolls.get(year.chamber);
    if (choices && choices.sourceId !== year.source_id) {
      for (const [rolls, yes] of [[year.yes_rolls, true], [year.no_rolls, false]]) {
        for (const roll of rolls) {
          const choice = choices.rolls.get(roll);
          if (choice === undefined) continue;
          shared++;
          if (choice === yes) agree++;
        }
      }
    }
    return {...year, shared, agree};
  });
}

async function fetchAnalysis(url, signal) {
  const response = await fetch(url, {signal});
  if (!response.ok) throw new Error(response.status);
  return response.json();
}

async function loadYears(member, peer, signal) {
  const path = "/archive/analysis/" + encodeURIComponent(member.bioguide);
  if (document.documentElement.dataset.static === "1") {
    if (!peer) return (await fetchAnalysis(path + ".json", signal)).years;
    const [memberData, peerData] = await Promise.all([
      fetchAnalysis(path + ".json", signal),
      fetchAnalysis("/archive/analysis/" + encodeURIComponent(peer.bioguide) + ".json", signal),
    ]);
    return compareAnnualVotes(memberData.years, peerData.years);
  }
  const url = new URL(path, location.origin);
  if (peer) url.searchParams.set("peer", peer.bioguide);
  return (await fetchAnalysis(url, signal)).years;
}

export function showAnalysis(container, member, members) {
  container.classList.add("member-analysis");
  const title = add(container, "h4", "Voting analysis");
  title.id = "member-voting-analysis";
  container.setAttribute("aria-labelledby", title.id);
  if (container.tagName !== "SECTION") container.setAttribute("role", "region");
  add(container, "p", "Annual measures from imported roll calls.", "note");

  const candidates = members.filter((peer) => peer.bioguide !== member.bioguide);
  const initialPeer = new URLSearchParams(location.search).get("peer");
  let peer = candidates.find((item) => item.bioguide === initialPeer);
  const form = add(container, "form", undefined, "analysis-peer");
  const search = field(form, "Find a comparison member", "input");
  search.type = "search";
  search.placeholder = "Name or Bioguide ID";
  const select = field(form, "Comparison member", "select");
  const compare = add(form, "button", "Compare");
  const clear = add(form, "button", "Clear comparison");
  clear.type = "button";

  const range = add(container, "div", undefined, "analysis-range");
  range.hidden = true;
  const from = field(range, "From year", "select");
  const through = field(range, "Through year", "select");
  const status = add(container, "p", undefined, "note");
  status.setAttribute("role", "status");
  const results = add(container, "div", undefined, "analysis-results");
  results.setAttribute("role", "region");
  results.setAttribute("aria-label", "Annual voting metrics");

  const methods = add(container, "details", undefined, "analysis-methods");
  add(methods, "summary", "How these measures are calculated");
  add(methods, "p", "Participation counts all recorded choices, including Present, except Not Voting. The denominator is the member’s recorded entries. Party independence measures how often the member votes against the majority of their party’s other members on yes/no votes. This measure covers Democrats and Republicans and excludes party ties. Peer agreement measures how often both members cast the same vote on shared yes/no roll calls. The selected-years rate uses total counts across the range.", "note");

  let request;
  let data = [];
  function searchPeers() {
    const query = search.value.trim().toLocaleLowerCase();
    const matches = candidates.filter((item) =>
      (item.name + " " + item.bioguide).toLocaleLowerCase().includes(query),
    );
    const pending = select.value || peer?.bioguide;
    select.replaceChildren();
    option(select, "", matches.length ? "Select a member" : "No matching members");
    for (const item of matches) option(select, item.bioguide, item.name + " · " + item.bioguide);
    if (matches.some((item) => item.bioguide === pending)) select.value = pending;
    if (query && matches.length === 1) select.value = matches[0].bioguide;
    compare.disabled = !select.value;
  }

  function render() {
    results.replaceChildren();
    results.removeAttribute("tabindex");
    if (!data.length) return;
    results.tabIndex = 0;
    const table = add(results, "table");
    add(table, "caption", peer ? "Annual voting metrics · Comparison with " + peer.name : "Annual voting metrics", "analysis-caption");
    const header = add(add(table, "thead"), "tr");
    const labels = ["Year and chamber", "Participation", "Party independence"];
    if (peer) labels.push("Peer agreement");
    for (const label of labels) add(header, "th", label).scope = "col";
    const body = add(table, "tbody");
    const rows = data.filter(r => r.year >= Number(from.value) && r.year <= Number(through.value));
    if (rows.length > 1) {
      const totals = {year:"Selected years"};
      for (const key of ["recorded","participated","party_comparable","party_agree","shared","agree"]) {
        totals[key] = rows.reduce((sum, row) => sum + row[key], 0);
      }
      rows.unshift(totals);
    }
    for (const year of rows) {
      const row = add(body, "tr");
      row.setAttribute("role", "row");
      const heading = add(row, "th", year.year);
      heading.scope = "row";
      const chamber = year.chamber === "house" ? "House" : "Senate";
      const party = {D: "Democratic", R: "Republican", I: "Independent"}[year.party] || year.party;
      if (year.chamber) add(heading, "span", [chamber, party].filter(Boolean).join(" · "));
      else row.classList.add("analysis-total");
      metric(row, labels[1], year.participated, year.recorded, "analysis-participation");
      metric(row, labels[2], year.party_comparable - year.party_agree, year.party_comparable, "analysis-independence");
      if (peer) metric(row, labels[3], year.agree, year.shared, "analysis-agreement");
    }
  }

  function updateRange(changed, other, inverted) {
    if (inverted) other.value = changed.value;
    render();
  }

  async function load() {
    request?.abort();
    const current = new AbortController();
    request = current;
    clear.hidden = !peer;
    data = [];
    range.hidden = true;
    status.textContent = "Loading voting analysis…";
    results.removeAttribute("tabindex");
    results.setAttribute("aria-busy", "true");
    results.replaceChildren();

    try {
      const annual = await loadYears(member, peer, current.signal);
      if (current.signal.aborted || !container.isConnected) return;
      data = annual.sort((a, b) => a.year - b.year || a.chamber.localeCompare(b.chamber));
      const years = [...new Set(data.map((item) => String(item.year)))];
      const previousFrom = from.value;
      const previousThrough = through.value;
      for (const control of [from, through]) {
        control.replaceChildren();
        for (const year of years) option(control, year);
      }
      from.value = years.includes(previousFrom) ? previousFrom : years[0] || "";
      through.value = years.includes(previousThrough) ? previousThrough : years.at(-1) || "";
      range.hidden = years.length < 2;
      status.textContent = data.length ? "" : "No imported roll calls for this member.";
      render();
    } catch {
      if (current.signal.aborted || !container.isConnected) return;
      data = [];
      range.hidden = true;
      status.textContent = "Could not load voting analysis.";
      const retry = add(results, "button", "Retry");
      retry.onclick = load;
    } finally {
      if (!current.signal.aborted) results.removeAttribute("aria-busy");
    }
  }

  function setPeer(next) {
    peer = next;
    const url = new URL(location.href);
    if (peer) url.searchParams.set("peer", peer.bioguide);
    else url.searchParams.delete("peer");
    history.replaceState(history.state, "", url);
    load();
  }

  from.onchange = () => updateRange(from, through, Number(from.value) > Number(through.value));
  through.onchange = () => updateRange(through, from, Number(through.value) < Number(from.value));
  search.oninput = searchPeers;
  select.onchange = () => { compare.disabled = !select.value; };
  form.onsubmit = (event) => {
    event.preventDefault();
    const next = candidates.find((item) => item.bioguide === select.value);
    if (next) setPeer(next);
  };
  clear.onclick = () => {
    select.value = "";
    search.value = "";
    setPeer(undefined);
    searchPeers();
    search.focus();
  };

  searchPeers();
  load();
}
