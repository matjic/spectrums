import assert from 'node:assert/strict';
import test from 'node:test';
import {chamberMajority, partyColors} from '../src/majority.mjs';

test('both chambers have a tint and legend through the 119th Congress', () => {
  for (const chamber of ['house', 'senate']) {
    for (let congress = 1; congress <= 119; congress++) {
      const {party, color, label} = chamberMajority(chamber, congress);
      assert.match(color, /^#[0-9a-f]{6}$/);
      assert.match(label, new RegExp(chamber, 'i'));
      if (party !== 'D' && party !== 'R') assert.equal(color, partyColors.get(party));
    }
    assert.equal(chamberMajority(chamber, 120), null);
  }
});

test('divided control, coalitions, and changes during a Congress', () => {
  assert.equal(chamberMajority('house', 3).party, 'Anti-Administration Party');
  assert.equal(chamberMajority('senate', 3).party, 'Pro-Administration Party');
  assert.match(chamberMajority('house', 18).label, /plurality/);
  assert.match(chamberMajority('senate', 18).label, /coalition/);
  assert.equal(chamberMajority('house', 65).party, 'D');
  assert.equal(chamberMajority('house', 72).party, 'D');
  assert.equal(chamberMajority('senate', 72).party, 'R');
  assert.match(chamberMajority('senate', 107).label, /Democratic/);
  assert.equal(chamberMajority('senate', 117).party, 'D');
  assert.equal(chamberMajority('house', 118).party, 'R');
  assert.equal(chamberMajority('senate', 118).party, 'D');
  assert.equal(chamberMajority('senate', 119).party, 'R');
});
