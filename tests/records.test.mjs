import assert from 'node:assert/strict';
import test from 'node:test';
import {buildRoster, jurisdictionLabel, matchesMember, searchEvidence} from '../src/records.mjs';

const cast = {id: 'G000001', name: 'García (TX)', state: 'TX', party: 'D', choice: 'Aye'};
const withdrawn = {id: 'S000002', name: 'Smith', state: 'XX', party: 'R', choice: 'Not Voting'};
const item = {
  speaker: 'María García',
  date: '2024-04-12',
  kind: 'Floor remarks',
  event_id: 'floor-01',
  member_id: cast.id,
  locator: 'H2328',
  summary: 'Discussed warrants.',
};
const release = {...item, kind: 'Office release', date: '2024-03-18', event_id: 'office-01'};

test('joins statements and passage choices without losing amendment-only entries', () => {
  const roster = buildRoster({
    votes: [{casts: [cast, withdrawn]}, {casts: [{...cast, choice: 'Not Voting'}]}],
    evidence: [item, release],
  });
  assert.deepEqual(roster, [
    {...cast, display: item.speaker, passage: 'Not Voting', items: [item, release]},
    {...withdrawn, display: withdrawn.name, passage: null, items: []},
  ]);
});

test('looks up a member by both names, state, or exact identifier', () => {
  const member = {...cast, display: item.speaker};
  for (const query of ['', '  MARIA GARCÍA  ', 'Garcia (TX)', 'G000001', 'tx']) {
    assert.equal(matchesMember(member, query), true, query);
  }
  assert.equal(matchesMember(member, 'G00000'), false);
  assert.equal(matchesMember({...member, display: 'Maine', state: 'OH'}, 'ME'), false);
  assert.equal(matchesMember({...withdrawn, display: withdrawn.name}, 'xx'), true);
});

test('uses roster names and jurisdictions while preserving the Clerk label and missing passage vote', () => {
  const member = {...withdrawn, name:'Norton', full_name:'Eleanor Holmes Norton', jurisdiction:'DC', choice:'Aye'};
  const [row] = buildRoster({votes:[{casts:[member]}, {casts:[]}], evidence:[]});
  assert.equal(row.display, 'Eleanor Holmes Norton');
  assert.equal(row.name, 'Norton');
  assert.equal(row.choice, 'Aye');
  assert.equal(row.passage, null);
  assert.equal(jurisdictionLabel(row), 'District of Columbia');
  for (const query of ['Eleanor', 'dc', 'XX', 'district of columbia']) {
    assert.equal(matchesMember(row, query), true, query);
  }
});

test('requires every evidence term across fields and filters by exact kind', () => {
  const evidence = [item, release];
  assert.deepEqual(searchEvidence(evidence, '  H2328 MARIA 2024-04 floor-01 warrants g000001 '), [item]);
  assert.deepEqual(searchEvidence(evidence, 'garcia', 'Office release'), [release]);
  assert.deepEqual(searchEvidence(evidence, '', 'office release'), []);
  assert.deepEqual(searchEvidence(evidence, 'garcia missing'), []);
  assert.deepEqual(searchEvidence(evidence, ' '), evidence);
});
