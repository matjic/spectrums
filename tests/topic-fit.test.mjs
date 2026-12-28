import assert from "node:assert/strict";
import {test} from "node:test";
import {dot, fit, fitTopic, splitStability, voteColumns} from "../src/topic-fit.mjs";

test("vote columns center cast votes and impute absence at the mean", () => {
  const columns = voteColumns([
    {choices: Int8Array.of(1, -1, 0, 1)},
    {choices: Int8Array.of(0, 0, 0, 0)}
  ]);
  const expected = [1 / 3, -2 / 3, 0, 1 / 3];
  columns[0].forEach((value, i) => assert.ok(Math.abs(value - expected[i]) < 1e-15));
  assert.deepEqual([...columns[1]], [0, 0, 0, 0]);
});

for (const repetitions of [1, 120]) {
  test(`PCA recovers component variances and projected scores with ${repetitions * 3} columns`, () => {
    const basis = [[3, -3, 0, 0], [1, 1, -1, -1], [0, 0, 1, -1]];
    const columns = Array.from({length: repetitions * 3}, (_, i) => basis[i % 3]);
    const components = fit(columns, 3);
    for (const [i, {weights, scores, variance}] of components.entries()) {
      assert.ok(Math.abs(variance - [0.75, 1 / 6, 1 / 12][i]) < 1e-9);
      assert.ok(Math.abs(dot(weights, weights) - 1) < 1e-12);
      const largest = weights.reduce((a, b) => Math.abs(a) > Math.abs(b) ? a : b);
      assert.ok(largest > 0);
      for (const earlier of components.slice(0, i)) {
        assert.ok(Math.abs(dot(weights, earlier.weights)) < 1e-10);
      }
      const alignment = dot(scores, basis[i]) / Math.sqrt(dot(scores, scores) * dot(basis[i], basis[i]));
      assert.ok(Math.abs(alignment) > 1 - 1e-9);
      for (const [member, score] of scores.entries()) {
        const projected = columns.reduce((sum, column, j) => sum + column[member] * weights[j], 0);
        assert.equal(score, projected);
      }
    }
  });
}

test("insufficient participation leaves the projection empty", async () => {
  assert.deepEqual(await fitTopic({people: Array(5), bills: Array(8)}), {
    components: [], columns: [], stability: [null, null]
  });
});

test("repeated opening votes with only one independent split leave the map empty", async () => {
  const bills = Array.from({length: 6}, () => ({choices: [1, 1, 1, -1, -1, -1]}));
  assert.deepEqual(await fitTopic({people: Array(6), bills}), {
    components: [], columns: [], stability: [null, null]
  });
});

test("rank-deficient splits leave both stability estimates absent", async () => {
  const bills = Array.from({length: 8}, (_, i) => ({id: String(i)}));
  const columns = bills.map(() => [1, -1, 0]);
  assert.throws(() => fit(columns), /insufficient independent variation/);
  assert.deepEqual(await splitStability(bills, columns), [null, null]);
});

test("split stability hashes the same bill IDs across successive fits", async () => {
  const basis = [[3, -3, 0, 0], [1, 1, -1, -1], [0, 0, 1, -1]];
  const bills = Array.from({length: 17}, (_, i) => ({id: `118-hr-${i}`}));
  const columns = bills.map((_, i) => basis[i % 3]);
  const first = await splitStability(bills, columns);
  const second = await splitStability(bills, columns);
  assert.deepEqual(first, second);
  for (const estimate of first) assert.ok(estimate > 1 - 1e-9);
});
