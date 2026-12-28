import assert from 'node:assert/strict';
import test from 'node:test';
import {coverageEnd, historyData, linePath, periodYears} from '../src/history.mjs';

test('connects adjacent Congresses across 2001 and breaks at missing comparisons', () => {
  const rows = [
    {congress: 106, value: 0}, {congress: 107, value: 0.2},
    {congress: 108, value: null}, {congress: 109, value: 0.3},
    {congress: 111, value: 0.6}
  ];
  assert.equal(linePath(rows, x => x, y => y * 100), 'M106,0L107,20M109,30M111,60');
});

test('history years match the spectrum timeline', () => {
  assert.equal(periodYears(1), '1789–1791');
  assert.equal(periodYears(106), '1999–2000');
  assert.equal(periodYears(107), '2001–2002');
  assert.equal(periodYears(119), '2025–2026');
  assert.equal(periodYears(120), '2027–2028');
});

test('the first roll from either chamber opens the new session', () => {
  const rows = [{year: 2026, imported: 383}, {year: 2027, chamber: 'house', imported: 0}];
  assert.deepEqual(coverageEnd(rows), {congress: 119, year: 2026});
  rows.unshift({year: 2027, chamber: 'senate', imported: 1});
  assert.deepEqual(coverageEnd(rows), {congress: 120, year: 2027});
  rows.push({year: 2028, imported: 1}, {year: 2029, imported: 1});
  assert.deepEqual(coverageEnd(rows), {congress: 120, year: 2028});
  assert.deepEqual(coverageEnd([], 2024), {congress: 118, year: 2024});
});

test('static history shares chamber totals and restores sparse member records', async t => {
  const doc = {documentElement: {dataset: {static: "1"}}};
  t.mock.method(globalThis, 'fetch', async url => {
    requests.push(url);
    if (url.startsWith('/archive/')) return Response.json([]);
    if (url.endsWith('/totals.json')) return Response.json(totals);
    if (url.endsWith('/members/10.json')) return Response.json({I000001: {1: member, 3: member}});
    return new Response(null, {status: 404});
  });
  const originalDocument = globalThis.document;
  globalThis.document = doc;
  t.after(() => {
    if (originalDocument === undefined) delete globalThis.document;
    else globalThis.document = originalDocument;
  });

  const requests = [];
  const totals = [
    {congress: 1, rolls: 42, dimensions: 2, fitted: 14},
    {congress: 2, rolls: 20, dimensions: null, fitted: 0},
    {congress: 3, rolls: 30, dimensions: 1, fitted: 8},
  ];
  const member = {id: 'I000001', name: 'Example Member', party: 'I', shared: 20, opposed: 5};
  assert.deepEqual(await historyData('senate', 'passage,other', 'I000001'), [
    {...totals[0], members: [member]},
    {...totals[1], members: []},
    {...totals[2], members: [member]},
  ]);

  const chamberRows = totals.map(row => ({...row, members: []}));
  assert.deepEqual(await historyData('senate', 'passage,other', ''), chamberRows);
  assert.deepEqual(await historyData('senate', 'passage,other', 'I000045'), chamberRows);
  assert.deepEqual(requests, [
    '/data/history/senate/passage,other/totals.json',
    '/data/history/senate/passage,other/members/10.json',
  ]);

  doc.documentElement.dataset = {};
  await historyData('senate', 'passage,other', 'I000001', 'example');
  assert.equal(requests.at(-1),
    '/archive/spectrum/history.json?chamber=senate&types=passage%2Cother&member=I000001&topic=example');
});
