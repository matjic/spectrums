import assert from 'node:assert/strict';
import test from 'node:test';
import {effectiveDimensions, topicMetrics} from '../src/topic-metrics.mjs';

test('effective dimensions account for identical and orthogonal columns', () => {
  assert.equal(effectiveDimensions([]), null);
  assert.equal(effectiveDimensions([[0, 0]]), null);
  assert.equal(effectiveDimensions([[1, -1], [1, -1]]), 1);
  assert.equal(effectiveDimensions([[1, -1], [1, 1]]), 2);
  assert.equal(effectiveDimensions([[1, 0], [0, 1], [1, 0]]), 1.8);
});

test('topic history uses ballot parties and excludes the member and tied peers', () => {
  const roster = ['a', 'b', 'c', 'd', 'e'].map(id => ({id, name: id, party: 'D'}));
  const bills = [
    {choices: Int8Array.of(1, 1, -1, 0), parties: Int8Array.of(-1, -1, -1, 0)},
    {choices: Int8Array.of(1, 1, -1, 0), parties: Int8Array.of(1, 1, 0, 0)}
  ];
  const metrics = topicMetrics({bills, people: roster.slice(0, 4), extra: roster.slice(4)});
  assert.equal(metrics.rolls, 2);
  assert.equal(metrics.fitted, 4);
  assert.equal(metrics.dimensions, 1);
  assert.deepEqual(metrics.members.map(({id, shared, opposed, party_shared, party_opposed}) =>
    [id, shared, opposed, party_shared, party_opposed]), [
    ['a', 0, 0, 1, 0],
    ['b', 0, 0, 1, 0],
    ['c', 2, 2, 1, 1],
    ['d', 0, 0, 0, 0],
    ['e', 0, 0, 0, 0]
  ]);
});
