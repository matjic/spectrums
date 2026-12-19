import assert from 'node:assert/strict';
import test from 'node:test';
import {linePath, periodYears} from '../src/history.mjs';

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
});
