// Public links use repeated subject parameters. Commas are part of many CRS labels.
export function topicFrom(params) {
  const area = params.get("area")?.trim() || "";
  const subjects = [...new Set(params.getAll("subject").map(s => s.trim()).filter(Boolean))].sort();
  return area || subjects.length ? JSON.stringify({area, subjects, all:subjects.length > 1 && params.get("match") === "all"}) : "";
}

export function writeTopic(params, topic) {
  for (const key of ["area","subject","match"]) params.delete(key);
  if (!topic) return;
  const {area, subjects, all} = JSON.parse(topic);
  if (area) params.set("area", area);
  for (const s of subjects) params.append("subject", s);
  if (all) params.set("match", "all");
}

export function topicLabel(topic) {
  if (!topic) return "All topics";
  const {area, subjects, all} = JSON.parse(topic);
  return [area, subjects.length > 1 ? (all ? "All of " : "Any of ") + subjects.join(" · ") : subjects[0]].filter(Boolean).join(" / ");
}

const fold = s => (s || "").toLowerCase();
export function facets(catalog, period, area, selected, all) {
  const areas = new Map(), counts = new Map();
  const names = new Map(catalog.subjects.map(s => [fold(s),s]));
  const chosen = [...selected].map(s => names.get(fold(s)) || s);
  let matches = 0;
  for (const [congress, policy, ids] of catalog.measures) {
    if (policy && !areas.has(fold(policy))) areas.set(fold(policy), {name:policy, count:0});
    if (congress !== period) continue;
    if (policy) areas.get(fold(policy)).count++;
    if (area && fold(area) !== fold(policy)) continue;
    const tags = ids.map(i => catalog.subjects[i]);
    for (const tag of tags) counts.set(tag, (counts.get(tag) || 0) + 1);
    if (!chosen.length || (all ? chosen.every(s => tags.includes(s)) : chosen.some(s => tags.includes(s)))) matches++;
  }
  return {areas, counts, matches};
}

const el = id => document.getElementById(id);
function add(parent, tag, text) {
  const child = document.createElement(tag);
  child.textContent = text;
  parent.append(child);
  return child;
}

function includedVotes(topic, rolls) {
  const panel = el("topic-votes");
  panel.hidden = !topic || !rolls;
  panel.open = false;
  const list = el("topic-list");
  list.replaceChildren();
  if (panel.hidden) return;
  const measures = new Set(rolls.map(r => r.bill_id)).size;
  el("topic-count").textContent = rolls.length + " qualifying roll " + (rolls.length === 1 ? "call" : "calls") +
    " · " + measures + (measures === 1 ? " measure" : " measures");
  for (const r of rolls) {
    const item = add(list,"li","");
    add(item,"a",r.year + " roll " + r.number + " · " + r.measure + " · " + r.title).href = r.url;
    const bill = r.bill_id.split("-").slice(1).join(" ").toUpperCase();
    add(item,"div",[r.linked ? "Matched through " + bill : "Passage", r.area, ...r.subjects].filter(Boolean).join(" · "));
  }
}

export function topicPicker(apply) {
  const panel = el("topics"), area = el("policy-area"), search = el("subject-search");
  const results = el("subject-options"), mode = el("subject-mode");
  const cache = new Map();
  let chamber, period, current, catalog, chosen, ordered, revision = 0;

  function preview() {
    const {matches} = facets(catalog, period, area.value, chosen, mode.value === "all");
    el("topic-preview").textContent = matches.toLocaleString() + " matching " + (matches === 1 ? "measure" : "measures") + " before vote filters";
    mode.disabled = chosen.size < 2;
    const tags = el("chosen-subjects");
    tags.replaceChildren();
    for (const name of chosen) {
      const button = add(tags,"button",name + " ×");
      button.type = "button";
      button.setAttribute("aria-label","Remove " + name);
      button.onclick = () => {
        chosen.delete(name);
        preview();
        showResults();
        search.focus();
      };
    }
    for (const input of results.querySelectorAll("input")) {
      input.disabled = chosen.size >= 32 && !input.checked;
    }
    el("topic-limit").hidden = chosen.size < 32;
  }

  function showResults() {
    const words = fold(search.value).trim().split(/\s+/);
    const found = ordered.filter(([name]) => words.every(w => fold(name).includes(w)));
    results.replaceChildren();
    results.scrollTop = 0;
    if (!found.length) add(results,"p","No subject matches this search.");
    // Render in batches so the older vocabulary stays inexpensive to browse.
    let start = 0;
    function more() {
      for (const [name, n] of found.slice(start,start+60)) {
        const label = add(results,"label","");
        const box = add(label,"input","");
        box.type = "checkbox";
        box.value = name;
        box.checked = chosen.has(name);
        box.disabled = chosen.size >= 32 && !box.checked;
        add(label,"span",name);
        add(label,"small",String(n));
        box.onchange = () => {
          if (box.checked) chosen.add(name);
          else chosen.delete(name);
          preview();
        };
      }
      start += 60;
      if (start < found.length) {
        const next = add(results,"button","Show more subjects");
        next.type = "button";
        next.onclick = () => { next.remove(); more(); };
      }
    }
    more();
  }

  function updateArea() {
    const {counts} = facets(catalog,period,area.value,chosen,false);
    ordered = catalog.subjects.map(s => [s,counts.get(s) || 0])
      .sort(([a,n],[b,m]) => m-n || a.localeCompare(b));
    showResults();
    preview();
  }

  async function edit() {
    const token = ++revision;
    el("topic-form").hidden = true;
    el("topic-early").hidden = period >= 107;
    const status = el("topic-status");
    status.textContent = "";
    if (period < 107) return;
    status.textContent = "Loading congressional subjects…";
    if (!cache.has(chamber)) {
      const selectedChamber = encodeURIComponent(chamber);
      const url = document.documentElement.dataset.static === "1"
        ? `/panels/${selectedChamber}/topics.json`
        : `/archive/spectrum/topics.json?chamber=${selectedChamber}`;
      cache.set(chamber, fetch(url).then(response => {
        if (!response.ok) throw Error();
        return response.json();
      }));
    }
    try {
      const data = await cache.get(chamber);
      if (token !== revision) return;
      catalog = data;
    } catch {
      if (token !== revision) return;
      cache.delete(chamber);
      status.textContent = "Couldn’t load subjects. Close and reopen to retry.";
      return;
    }
    const draft = current ? JSON.parse(current) : {area:"",subjects:[]};
    const names = new Map(catalog.subjects.map(s => [fold(s),s]));
    chosen = new Set(draft.subjects.map(s => names.get(fold(s)) || s));
    const {areas} = facets(catalog,period,"",chosen,false);
    if (draft.area && !areas.has(fold(draft.area))) areas.set(fold(draft.area),{name:draft.area,count:0});
    area.replaceChildren(new Option("All policy areas",""));
    for (const {name,count} of [...areas.values()].sort((a,b)=>a.name.localeCompare(b.name))) {
      area.add(new Option(name + " (" + count + ")",name));
    }
    area.value = areas.get(fold(draft.area))?.name || "";
    mode.value = draft.all ? "all" : "any";
    search.value = "";
    status.textContent = "";
    el("topic-scope").textContent = (chamber === "house" ? "House" : "Senate") + " · Congress " + period;
    el("topic-form").hidden = false;
    updateArea();
  }

  panel.ontoggle = () => { if (panel.open && period) edit(); };
  area.onchange = updateArea;
  search.oninput = showResults;
  mode.onchange = preview;
  el("topic-form").onsubmit = e => {
    e.preventDefault();
    const params = new URLSearchParams({area:area.value, match:mode.value});
    for (const s of chosen) params.append("subject",s);
    panel.open = false;
    apply(topicFrom(params));
  };
  el("clear-topic").onclick = () => { panel.open = false; apply(""); };
  return (c,n,topic,rolls) => {
    const changed = chamber !== c || period !== n || current !== topic;
    chamber = c;
    period = n;
    current = topic;
    el("topic-name").textContent = topicLabel(topic);
    el("clear-topic").hidden = !topic;
    el("topic-note").hidden = !topic;
    includedVotes(topic,rolls);
    if (panel.open && changed) edit();
  };
}
