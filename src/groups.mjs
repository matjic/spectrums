function add(parent, tag, text) {
  const element = document.createElement(tag);
  if (text) element.textContent = text;
  parent.append(element);
  return element;
}

const groupRequests = new Map();

export async function fetchGroups(congress, chamber = 'house') {
  const period = encodeURIComponent(congress);
  const selectedChamber = encodeURIComponent(chamber);
  const key = globalThis.document?.documentElement.dataset.static === '1'
    ? `/panels/${selectedChamber}/groups/${period}.json`
    : `/archive/groups/${period}?chamber=${selectedChamber}`;
  if (!groupRequests.has(key)) {
    const request = fetch(key)
      .then(response => {
        if (!response.ok) throw new Error('Group request failed');
        return response.json();
      })
      .catch(error => {
        groupRequests.delete(key);
        throw error;
      });
    groupRequests.set(key, request);
  }
  return groupRequests.get(key);
}

export function showGroups(container, congress, members, onFilter, records, preferred, chamber = 'house') {
  const label = add(container, 'label', 'Highlight members ');
  const select = add(label, 'select');
  add(select, 'option', 'All members').value = '';

  const sources = add(container, 'details');
  add(sources, 'summary', 'Group coverage and sources');
  const availability = add(sources, 'p');
  availability.className = 'note';
  const status = add(sources, 'p');
  status.className = 'note';
  status.setAttribute('role', 'status');
  status.hidden = true;
  const links = add(sources, 'ul');
  links.hidden = true;

  if (!records) {
    select.disabled = true;
    availability.textContent = 'Highlighting groups are unavailable for this Congress.';
    onFilter(null);
    return;
  }

  const plotted = new Set(members.map(member => member.id));
  const options = new Map();
  const missing = [];
  const categories = [
    ['committees', 'Committees'],
    ['leadership', 'Leadership'],
  ];
  if (chamber === 'house') categories.push(['caucuses', 'Caucuses']);
  for (const [category, title] of categories) {
    const rows = records[category].filter(row => plotted.has(row.bioguide));
    if (!rows.length) {
      missing.push(title.toLowerCase());
      continue;
    }
    const group = add(select, 'optgroup');
    group.label = title;
    const byName = new Map();
    for (const row of rows) {
      if (!byName.has(row.name)) byName.set(row.name, []);
      byName.get(row.name).push(row);
    }
    const appendOption = (name, assignments, key) => {
      const count = new Set(assignments.map(row => row.bioguide)).size;
      options.set(key, { name, assignments });
      add(group, 'option', name + ' (' + count + ')').value = key;
    };
    if (category === 'leadership') appendOption('All recorded leadership', rows, 'leadership');
    for (const name of [...byName.keys()].sort((a, b) => a.localeCompare(b))) {
      appendOption(name, byName.get(name), category + ':' + name);
    }
  }

  const coverage = 'Coverage varies by Congress. Committees use Congress-level records or dated rosters. Leadership roles missing an end date appear only in the Congress where they began. '
    + (chamber === 'house' ? 'Caucuses use available published member lists.' : 'Caucus coverage is limited to the House.');
  availability.textContent = missing.length
    ? 'No records for listed members in ' + missing.join(', ') + '. ' + coverage
    : coverage;
  select.disabled = options.size === 0;

  function applySelection() {
    const selection = options.get(select.value);
    links.replaceChildren();
    status.hidden = !selection;
    if (!selection) {
      status.textContent = '';
      links.hidden = true;
      onFilter(null);
      return;
    }

    const ids = new Set(selection.assignments.map(row => row.bioguide));
    status.textContent = ids.size + ' of ' + plotted.size + ' listed members match ' + selection.name + '.';
    const shown = new Set();
    for (const { name, url, snapshot } of selection.assignments) {
      if (!url || !/^https?:\/\//i.test(url)) continue;
      const key = [name, url, snapshot].join('\n');
      if (shown.has(key)) continue;
      shown.add(key);
      const item = add(links, 'li');
      add(item, 'a', name + (snapshot ? ' · roster snapshot ' + snapshot : ' · source')).href = url;
    }
    links.hidden = shown.size === 0;
    onFilter(ids);
  }

  select.addEventListener('change', applySelection);
  select.value = options.has(preferred) ? preferred : '';
  applySelection();
}
