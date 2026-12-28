import {buildRoster, jurisdictionLabel, matchesMember, searchEvidence} from './records.mjs';

const byId = id => document.getElementById(id);
function add(parent, tag, text = '', className = '') {
  const element = document.createElement(tag);
  element.textContent = text;
  element.className = className;
  parent.append(element);
  return element;
}

function statement(parent, item) {
  const event = add(parent, 'div', '', 'event');
  add(event, 'h3', item.speaker);
  add(event, 'small', item.date+' · '+item.kind+' · Paraphrase');
  add(event, 'p', item.summary);
  const publisher = item.kind === 'Office release' ? 'Jayapal’s office · ' : '';
  add(event, 'a', publisher+item.locator+' ↗').href = item.url;
  return event;
}

function render(data) {
  const roster = buildRoster(data);
  const members = new Map(roster.map(m => [m.id, m]));
  const withEvidence = roster.filter(m => m.items.length);
  const params = new URLSearchParams(location.search);
  let current = members.get(params.get('member')) ?? members.get('J000298');
  const input = byId('search'), list = byId('members'), detail = byId('detail');
  const comparison = byId('comparison'), query = byId('query'), kind = byId('kind');
  byId('coverage').textContent = data.evidence.length+' statement summaries for '+withEvidence.length+' members';

  for (const [label, group] of [['With statements', withEvidence], ['Votes only', roster.filter(m => !m.items.length)]]) {
    const options = add(comparison, 'optgroup');
    options.label = label;
    for (const m of group) options.append(new Option(m.display+' · '+m.party+' · '+jurisdictionLabel(m), m.id));
  }
  comparison.value = members.has(params.get('compare')) ? params.get('compare') : '';

  function showRecord(member) {
    const previous = current;
    current = member;
    if (comparison.value === current.id) comparison.value = previous.id === current.id ? "" : previous.id;
    for (const option of comparison.options) option.disabled = option.value === current.id;
    for (const b of list.children) b.setAttribute('aria-pressed', b.value === current.id);
    const other = members.get(comparison.value);
    const selected = other ? [current, other] : [current];
    const url = new URL(location.href);
    url.searchParams.set('member', current.id);
    if (other) url.searchParams.set('compare', other.id);
    else url.searchParams.delete('compare');
    history.replaceState(null, '', url);
    byId('copied').textContent = '';
    detail.replaceChildren();
    const table = add(detail, 'table');
    table.setAttribute('aria-label','Member votes on April 12, 2024');
    const head = table.createTHead().insertRow();
    add(head, 'th', 'April 12, 2024');
    for (const m of selected) {
      const cell = add(head, 'th', m.display);
      cell.scope = 'col';
      add(cell, 'small', m.party+' · '+jurisdictionLabel(m)+' · '+m.id);
    }
    const body = table.createTBody();
    for (const [roll,label,key] of [[114,'Warrant amendment','choice'],[119,'Final passage','passage']]) {
      const row = body.insertRow();
      const cell = add(row,'th');
      cell.scope = 'row';
      add(cell,'a',label).href = 'https://clerk.house.gov/Votes/2024'+roll;
      add(cell,'small','Roll '+roll);
      for (const m of selected) {
        const choice = m[key];
        add(row, 'td', choice ?? 'No entry', choice === 'Aye' ? 'aye' : choice === 'No' ? 'no' : '');
      }
    }
    for (const m of selected) {
      if (!m.items.length) add(detail,'p','No statement from '+m.display+' is included in this sample.','note');
    }
    for (const item of data.evidence) {
      if (selected.some(m => m.id === item.member_id)) statement(detail, item);
    }
  }

  function filter() {
    const matches = roster.filter(m => matchesMember(m, input.value));
    list.replaceChildren();
    byId('status').textContent = matches.length+' of '+roster.length+' members · Search by name, jurisdiction code or Bioguide ID';
    for (const m of matches) {
      const button = add(list,'button',m.display);
      button.value = m.id;
      add(button,'small',m.party+' · '+jurisdictionLabel(m));
      button.onclick = () => showRecord(m);
    }
    if (!matches.length) {
      add(list,'p','No matching member. Try another name or jurisdiction code.','note');
      return;
    }
    showRecord(matches.includes(current) ? current : matches.find(m => m.id !== comparison.value) ?? matches[0]);
    list.scrollTop = Math.max(0,list.querySelector('[aria-pressed=true]').offsetTop-list.firstChild.offsetTop-60);
  }

  function search() {
    const matches = searchEvidence(data.evidence,query.value,kind.value);
    byId('count').textContent = matches.length ? matches.length+' of '+data.evidence.length+' statements' :
      'No matches in these selected statements. Try a shorter query or clear the filters.';
    const results = byId('results');
    results.replaceChildren();
    for (const item of matches) {
      const event = statement(results,item);
      add(event,'button','View member record ↑').onclick = () => {
        input.value = '';
        showRecord(members.get(item.member_id));
        filter();
        byId('records').scrollIntoView();
        input.focus({preventScroll:true});
      };
    }
  }

  input.oninput = filter;
  comparison.onchange = () => showRecord(current);
  byId('share').onclick = async () => {
    const url = new URL(location.href);
    url.hash = 'records';
    try {
      await navigator.clipboard.writeText(url.href);
      byId('copied').textContent = 'Link copied';
    } catch {
      byId('copied').textContent = 'Copy the URL from your address bar.';
    }
  };
  query.oninput = kind.onchange = search;
  byId('reset').onclick = () => {
    query.value = kind.value = '';
    search();
    query.focus();
  };
  filter();
  search();
}

fetch('/case.json').then(response => {
  if (!response.ok) throw Error(response.status);
  return response.json();
}).then(render).catch(error => {
  console.error(error);
  byId('status').textContent = 'Member records could not load. Reload or use the CSV downloads below.';
});

fetch('/features.json').then(r => r.json()).then(features => {
  byId('archive-link').hidden = !features.archive;
}).catch(() => {}); // The embedded case works independently of the archive.
