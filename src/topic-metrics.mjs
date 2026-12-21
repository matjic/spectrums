import {dot, voteColumns} from './topic-fit.mjs';

export function topicComparisons({bills, people, extra}) {
  const fitted = people.length;
  const rows = Array.from({length: fitted + extra.length}, () => ({
    opposed: 0, shared: 0, party_opposed: 0, party_shared: 0
  }));
  for (const {choices, parties} of bills) {
    let margin = 0;
    const partyMargin = [0, 0, 0];
    for (let i = 0; i < fitted; i++) {
      const vote = choices[i];
      margin += vote;
      if (vote && parties[i]) partyMargin[parties[i] + 1] += vote;
    }

    for (let i = 0; i < fitted; i++) {
      const vote = choices[i];
      if (!vote) continue;
      const row = rows[i];
      const others = margin - vote;
      if (others) {
        row.shared++;
        if (others * vote < 0) row.opposed++;
      }

      const party = parties[i];
      if (!party) continue;
      const peers = partyMargin[party + 1] - vote;
      if (peers) {
        row.party_shared++;
        if (peers * vote < 0) row.party_opposed++;
      }
    }
  }
  return rows;
}

export function effectiveDimensions(columns) {
  const members = columns[0]?.length ?? 0;
  if (members && columns.length > members) {
    // Both Gram matrices have the same nonzero eigenvalues.
    const transposed = Array.from({length: members}, () => new Float64Array(columns.length));
    for (let j = 0; j < columns.length; j++) {
      for (let i = 0; i < members; i++) transposed[i][j] = columns[j][i];
    }
    return effectiveDimensions(transposed);
  }

  let trace = 0;
  let squaredTrace = 0;
  for (let i = 0; i < columns.length; i++) {
    const column = columns[i];
    const diagonal = dot(column, column);
    trace += diagonal;
    squaredTrace += diagonal * diagonal;
    for (let j = 0; j < i; j++) {
      const entry = dot(column, columns[j]);
      squaredTrace += 2 * entry * entry;
    }
  }
  return squaredTrace > 0 ? trace * trace / squaredTrace : null;
}

export function topicMetrics(data) {
  const {bills, people, extra} = data;
  const comparisons = topicComparisons(data);
  const members = [...people, ...extra].map(({id, name, party}, i) => ({
    id, name, party, ...comparisons[i]
  }));
  return {rolls: bills.length, dimensions: effectiveDimensions(voteColumns(bills)),
    fitted: people.length, members};
}
