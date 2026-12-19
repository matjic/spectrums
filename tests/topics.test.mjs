import test from 'node:test';
import assert from 'node:assert/strict';
import {facets, topicFrom, writeTopic} from '../src/topics.mjs';

test('shared links round trip multiword subjects containing commas', () => {
  const query = new URLSearchParams('subject=A%2C+B&subject=Law&area=Health&match=all&congress=118');
  const topic = topicFrom(query);
  assert.deepEqual(JSON.parse(topic), {area:'Health',subjects:['A, B','Law'],all:true});
  writeTopic(query,topic);
  assert.equal(topicFrom(query),topic);
  writeTopic(query,'');
  assert.equal(query.toString(),'congress=118');
});

test('counts measures for this Congress and intersects the area with any or all subjects', () => {
  const data = {subjects:['A','B'], measures:[
    [117,'Energy',[0]], [118,'Health',[0,1]], [118,'HEALTH',[1]], [118,'Law',[0]]
  ]};
  const both = new Set(['A','B']);
  const filtered = facets(data,118,'health',both,false);
  assert.equal(filtered.matches,2);
  assert.equal(filtered.areas.get('health').count,2);
  assert.equal(filtered.counts.get('A'),1);
  assert.equal(facets(data,118,'Health',both,true).matches,1);
  assert.equal(facets(data,118,'',both,false).matches,3);
  assert.equal(facets(data,118,'',new Set(['missing']),false).matches,0);
});
