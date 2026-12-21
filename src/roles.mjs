function add(parent, tag, text, className) {
  const element = document.createElement(tag);
  if (text) element.textContent = text;
  if (className) element.className = className;
  parent.append(element);
  return element;
}

function source(row, href) {
  if (!href || !/^https?:\/\//i.test(href)) return;
  row.append(' · ');
  add(row, 'a', 'Source').href = href;
}

function chamberName(chamber) {
  return { house: 'House', senate: 'Senate', joint: 'Joint' }[chamber?.toLowerCase()] ?? chamber;
}

function congressName(congress) {
  const suffix = congress % 100 >= 11 && congress % 100 <= 13
    ? 'th'
    : ({ 1: 'st', 2: 'nd', 3: 'rd' }[congress % 10] ?? 'th');
  return congress + suffix + ' Congress';
}

function renderLeadership(body, leadership) {
  add(body, 'h4', 'Leadership');
  if (!leadership.length) {
    add(body, 'p', 'No leadership roles are recorded for this member.', 'note');
    return;
  }

  const list = add(body, 'ul');
  for (const role of [...leadership].sort((a, b) => (b.start_date ?? '').localeCompare(a.start_date ?? ''))) {
    const row = add(list, 'li', [role.title, chamberName(role.chamber)].filter(Boolean).join(' · '));
    const dates = [role.start_date ?? 'Start date unavailable', role.end_date ?? 'End date unavailable'];
    source(add(row, 'span', dates.join(' – '), 'note'), role.url);
  }
}

function renderCommittees(body, committees) {
  add(body, 'h4', 'Committee assignments');
  if (!committees.length) {
    add(body, 'p', 'No committee assignments are recorded for this member.', 'note');
    return;
  }

  const groups = new Map();
  for (const assignment of committees) {
    if (!groups.has(assignment.congress)) groups.set(assignment.congress, []);
    groups.get(assignment.congress).push(assignment);
  }
  const congresses = [...groups.keys()].sort((a, b) => b - a);
  const controls = add(body, 'div', '', 'role-filters');

  const searchLabel = add(controls, 'label', 'Search committees or roles');
  const search = add(searchLabel, 'input');
  search.type = 'search';

  const congressLabel = add(controls, 'label', 'Congress');
  const congress = add(congressLabel, 'select');
  add(congress, 'option', 'All Congresses').value = '';
  for (const number of congresses) add(congress, 'option', congressName(number)).value = number;

  const status = add(body, 'p', '', 'note');
  status.setAttribute('role', 'status');
  const results = add(body, 'div', '', 'role-results');

  function render() {
    results.replaceChildren();
    const terms = search.value.trim().toLowerCase().split(/\s+/u);
    let count = 0;

    for (const number of congresses) {
      if (congress.value && congress.value !== String(number)) continue;
      const matches = groups.get(number).filter(({ name, role, chamber }) => {
        const description = [name, role, chamberName(chamber)].join(' ').toLowerCase();
        return terms.every(term => description.includes(term));
      });
      if (!matches.length) continue;

      count += matches.length;
      add(results, 'h5', congressName(number));
      const list = add(results, 'ul');
      for (const assignment of matches) {
        const row = add(list, 'li', assignment.name);
        const metadata = [assignment.role, chamberName(assignment.chamber)];
        if (assignment.snapshot) metadata.push('Roster snapshot ' + assignment.snapshot);
        source(add(row, 'span', metadata.filter(Boolean).join(' · '), 'note'), assignment.url);
      }
    }

    status.textContent = count === 0
      ? 'No committee assignments match these filters.'
      : count + ' of ' + committees.length + ' assignments';
  }

  search.addEventListener('input', render);
  congress.addEventListener('change', render);
  render();
}

export function showRoles(container, member) {
  const panel = add(container, 'details', '', 'member-roles');
  add(panel, 'summary', 'Committees and leadership');
  const body = add(panel, 'div', '', 'role-body');

  let loaded = false;
  async function load() {
    if (loaded) return;
    loaded = true;
    body.replaceChildren();
    const status = add(body, 'p', 'Loading committee and leadership records…', 'note');
    status.setAttribute('role', 'status');
    try {
      const path = '/archive/roles/' + encodeURIComponent(member.bioguide);
      const response = await fetch(document.documentElement.dataset.static === '1' ? path + '.json' : path);
      if (!response.ok) throw new Error('Roles request failed');
      const { leadership, committees } = await response.json();
      status.remove();
      renderLeadership(body, leadership);
      renderCommittees(body, committees);
      add(body, 'p', 'The 107th–111th directories mainly list committees. Later rosters also include subcommittees. Each snapshot shows what the source listed on that date. Leadership coverage varies, and some dates follow congressional terms or lack an end date.', 'note');
    } catch {
      body.replaceChildren(status);
      status.textContent = 'Could not load committee and leadership records.';
      const retry = add(body, 'button', 'Retry');
      retry.type = 'button';
      retry.addEventListener('click', load);
      loaded = false;
    }
  }

  panel.addEventListener('toggle', () => {
    if (panel.open) load();
  });
}
