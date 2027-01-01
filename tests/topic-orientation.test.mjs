import test from "node:test";
import assert from "node:assert/strict";
import {align, nextOrientation, orientationIdentity, renderTopicSnapshot} from "../src/topic-orientation.mjs";

test("alignment recovers an orthogonal reflection and handles no overlap", () => {
  const points = [[1,3],[-2,5],[3,0]];
  const expected = [[0.6,0.8],[0.8,-0.6]];
  const {matrix, fit} = align(points.map(([x,y]) => [[x,y],[0.6*x+0.8*y,0.8*x-0.6*y]]), true);
  assert.ok(Math.abs(fit - 1) < 1e-12);
  for (const [i,row] of matrix.entries()) {
    for (const [j,value] of row.entries()) assert.ok(Math.abs(value - expected[i][j]) < 1e-12);
  }
  assert.equal(align([], true), null);
  assert.equal(align([[[1,0],[0,1]]], false), null);
});

test("a neighbor aligns to the already oriented reference using common member IDs", () => {
  const previous = {people:[{id:"a"},{id:"b"}]};
  const current = {people:[{id:"b"},{id:"c"}]};
  const fit = {components:[{scores:[1,2]}, {scores:[-2,-3]}]};
  const next = nextOrientation({...orientationIdentity("sign"), matrix:[[-1,0],[0,1]]},
    118, previous, fit, current, fit);
  assert.equal(next.shared, 1);
  assert.equal(next.reference, 118);
  assert.deepEqual(next.flipped, [true,false]);
});

test("snapshot rotates scores and evidence, projects vice presidents, and lists linked votes", () => {
  const data = {
    people:[{id:"a", name:"A", party:"D", state:"LA"}, {id:"b", name:"B", party:"R", state:"TX"}],
    extra:[{id:"c", name:"C", party:"I", state:"VT"}],
    bills:[{
      id:"roll-senate-118-1-1", year:2023, number:1, url:"https://example.com/roll",
      measure:"S. 1", title:"A bill", area:"Law", subjects:["Right of privacy","Other"],
      details:{bill_id:"118-s-1", member_tie:50, ayes:51, noes:50}, choices:Int8Array.of(1,-1), parties:Int8Array.of(-1,1),
      vp:"Test VP · Yea", vp_choice:"Yea"
    }],
    original:[2,3], available:{passage:1}, congress_rolls:10, congress_votes:new Map([["a",8]])
  };
  const fit = {components:[
    {scores:[1,-1], weights:[2], variance:0.8},
    {scores:[0.5,-0.5], weights:[1], variance:0.2}
  ], stability:[0.9,0.5]};
  const orientation = {...orientationIdentity("aligned"), matrix:[[0,-1],[1,0]]};
  const result = renderTopicSnapshot(data, fit, orientation, 118, "senate", {subjects:["right of privacy"]});
  assert.deepEqual(result.members.map(({x,y}) => [x,y]), [[-0.5,1],[0.5,-1],[null,null]]);
  assert.deepEqual(result.members.map(({votes,opposed,congress_votes}) => [votes,opposed,congress_votes]),
    [[1,1,8],[1,1,0],[0,0,0]]);
  assert.deepEqual(result.axes.map(({variance,stability}) => [variance,stability]), [[0.2,null],[0.8,null]]);
  assert.equal(result.axes[0].negative[0].id, null);
  assert.equal(result.axes[0].negative[0].weight, -1);
  assert.deepEqual(result.included[0].subjects, ["Right of privacy"]);
  assert.equal(result.included[0].bill_id, "118-s-1");
  const {x,y,votes,rolls} = result.vice_presidents[0];
  assert.equal(rolls[0].measure, "S. 1");
  assert.deepEqual(rolls[0].details, data.bills[0].details);
  assert.deepEqual([x,y,votes], [-0.5,1,1]);
});
