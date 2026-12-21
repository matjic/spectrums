import assert from "node:assert/strict";
import test from "node:test";
import {compareAnnualVotes} from "../src/analysis.mjs";

test("matches shared yes/no votes across peer party changes and keeps member annual counts", () => {
  const row = {year: 2023, chamber: "house", source_id: "A", party: "D",
    recorded: 6, participated: 5, party_agree: 2, yes_rolls: ["1", "2", "3"], no_rolls: ["4"]};
  const years = [
    row,
    {...row, year: 2024, chamber: "senate", source_id: "S1", yes_rolls: ["7"]},
  ];
  const peerYears = [
    {year: 2023, chamber: "house", source_id: "B", party: "R", yes_rolls: ["1", "4"], no_rolls: ["2"]},
    {year: 2023, chamber: "house", source_id: "B", party: "I", yes_rolls: ["3"], no_rolls: ["5"]},
    {year: 2024, chamber: "senate", source_id: "S1", yes_rolls: ["7"], no_rolls: []},
  ];
  assert.deepEqual(compareAnnualVotes(years, peerYears), [
    {...years[0], shared: 4, agree: 2},
    {...years[1], shared: 0, agree: 0},
  ]);
  assert.deepEqual(compareAnnualVotes(years, []).map(year => [year.shared, year.agree]), [[0, 0], [0, 0]]);
});
