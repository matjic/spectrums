import {dot} from "./topic-fit.mjs";
import {topicComparisons} from "./topic-metrics.mjs";

const lexical = (left, right) => Number(left > right) - Number(left < right);

export function orientationIdentity(mode) {
  return {mode, reference:null, shared:0, fit:null, matrix:[[1,0],[0,1]], flipped:[false,false]};
}

// The scales stabilize the fit without introducing scaling into the transform.
export function align(pairs, rotate) {
  let currentScale = 0, referenceScale = 0;
  for (const [current, reference] of pairs) {
    if (!current.every(Number.isFinite) || !reference.every(Number.isFinite)) return null;
    currentScale = Math.max(currentScale, ...current.map(Math.abs));
    referenceScale = Math.max(referenceScale, ...reference.map(Math.abs));
  }
  if (!currentScale || !referenceScale) return null;

  let xx = 0, xy = 0, yx = 0, yy = 0, currentEnergy = 0, referenceEnergy = 0;
  for (const [current, reference] of pairs) {
    const [x, y] = current.map(value => value / currentScale);
    const [u, v] = reference.map(value => value / referenceScale);
    xx += u * x;
    xy += u * y;
    yx += v * x;
    yy += v * y;
    currentEnergy += x * x + y * y;
    referenceEnergy += u * u + v * v;
  }

  let matrix, numerator;
  if (rotate) {
    const rc = xx + yy, rs = yx - xy, fc = xx - yy, fs = xy + yx;
    const rotation = Math.hypot(rc, rs), reflection = Math.hypot(fc, fs);
    if (!rotation && !reflection) return null;
    if (rotation >= reflection) {
      const c = rc / rotation, s = rs / rotation;
      matrix = [[c, -s], [s, c]];
      numerator = rotation;
    } else {
      const c = fc / reflection, s = fs / reflection;
      matrix = [[c, s], [s, -c]];
      numerator = reflection;
    }
  } else {
    matrix = [[xx < 0 ? -1 : 1, 0], [0, yy < 0 ? -1 : 1]];
    numerator = Math.abs(xx) + Math.abs(yy);
  }
  if (numerator <= 0) return null;
  return {matrix, fit:Math.min(1, numerator / Math.sqrt(currentEnergy) / Math.sqrt(referenceEnergy))};
}

export function nextOrientation(orientation, reference, previousData, previousFit, currentData, currentFit) {
  const next = {...orientationIdentity(orientation.mode), reference};
  if (previousFit.components.length < 2 || currentFit.components.length < 2) return next;
  const previousIndices = new Map(previousData.people.map(({id}, index) => [id, index]));
  const pairs = [];
  for (const [index, {id}] of currentData.people.entries()) {
    const earlier = previousIndices.get(id);
    if (earlier === undefined) continue;
    const point = currentFit.components.map(({scores}) => scores[index]);
    const previous = previousFit.components.map(({scores}) => scores[earlier]);
    pairs.push([point, orientation.matrix.map(row => dot(row, previous))]);
  }
  next.shared = pairs.length;
  const result = align(pairs, orientation.mode === "aligned");
  if (result) {
    Object.assign(next, result);
    if (orientation.mode === "sign") next.flipped = next.matrix.map((row, index) => row[index] < 0);
  }
  return next;
}

function transform(raw, matrix) {
  const [first, second] = raw;
  const trace = dot(first.scores, first.scores) / first.variance;
  return matrix.map(([a,b]) => {
    const scores = first.scores.map((score, index) => a * score + b * second.scores[index]);
    const weights = first.weights.map((weight, index) => a * weight + b * second.weights[index]);
    return {scores, weights, variance:dot(scores,scores) / trace};
  });
}

function subjectCorrelations(bills, weights) {
  const n = weights.length;
  const mean = weights.reduce((sum, weight) => sum + weight, 0) / n;
  const ss = weights.reduce((sum, weight) => sum + (weight - mean) ** 2, 0);
  if (ss <= 1e-12) return [];

  const totals = new Map();
  for (const [index, bill] of bills.entries()) {
    for (const tag of new Set(bill.subjects)) {
      const row = totals.get(tag) ?? {name:tag, count:0, sum:0};
      row.count++;
      row.sum += weights[index] - mean;
      totals.set(tag, row);
    }
  }
  return [...totals.values()]
    .filter(({count}) => count >= 5 && count + 5 <= n)
    .map(({name,count,sum}) => ({name, count, r:sum / Math.sqrt(ss * count * (1 - count / n))}))
    .sort((a,b) => Math.abs(b.r) - Math.abs(a.r) || lexical(a.name,b.name))
    .slice(0,5);
}

const linked = bill => bill.id.startsWith("roll-");

function axisDetails(data, {scores, weights, variance}, stability) {
  const {people, bills} = data;
  const pole = sign => bills.map((bill, index) => ({bill, weight:weights[index]}))
    .filter(({weight}) => sign * weight > 0)
    .sort((a,b) => Math.abs(b.weight) - Math.abs(a.weight))
    .slice(0,4)
    .map(({bill,weight}) => {
      const {id,measure,title,area,details,year,number,vp,url} = bill;
      return {id:linked(bill) ? null : id, measure,title,area,weight,details,year,number,vp,url};
    });
  const total = dot(scores,scores);
  const shares = new Map();
  for (const [index, {party}] of people.entries()) {
    shares.set(party, (shares.get(party) ?? 0) + scores[index] ** 2 / total);
  }
  return {
    party_shares:Object.fromEntries(shares),
    democratic_share:shares.get("D") ?? 0,
    subjects:bills.some(linked) ? [] : subjectCorrelations(bills, weights),
    variance, stability, positive:pole(1), negative:pole(-1)
  };
}

export function renderTopicSnapshot(data, fit, orientation, congress, chamber, topic) {
  const {people, extra, bills, original, available, congress_rolls, congress_votes} = data;
  const subjects = new Set(topic.subjects);
  const included = bills.map(bill => {
    const {year, number, url, measure, title, area, details} = bill;
    return {year, number, url, measure, title, area,
      subjects:bill.subjects.filter(subject => subjects.has(subject.toLowerCase())),
      bill_id:details?.bill_id ?? bill.bill_id ?? null, linked:linked(bill)};
  });
  const response = {axes:[], members:[], rolls:bills.length, available, chamber, included, congress_rolls};
  if (fit.components.length < 2) return response;

  const components = transform(fit.components, orientation.matrix);
  const comparisons = topicComparisons(data);
  const members = [...people, ...extra].map(({id,name,party,state}, index) => ({
    id, name, party, state, votes:0, ...comparisons[index],
    projected:false, x:components[0].scores[index] ?? null, y:components[1].scores[index] ?? null,
    congress_votes:congress_votes.get(id) ?? 0
  }));
  const vpVotes = new Map();
  for (const [index, bill] of bills.entries()) {
    const {choices, vp, vp_choice:choice, year, number, url} = bill;
    let yes = 0, votes = 0;
    for (const [i, vote] of choices.entries()) {
      if (!vote) continue;
      members[i].votes++;
      yes += Number(vote > 0);
      votes++;
    }
    if (vp && choice) {
      const name = bill.vp_name ?? vp.split(" · ")[0];
      const row = vpVotes.get(name) ?? {id:"vp-" + name, name, x:0, y:0, votes:0, rolls:[]};
      const residual = Number(choice === "Yea") - yes / Math.max(1,votes);
      row.x += residual * components[0].weights[index];
      row.y += residual * components[1].weights[index];
      row.votes++;
      row.rolls.push({number, year, choice, url, measure:bill.measure, details:bill.details});
      vpVotes.set(name,row);
    }
  }
  const vice_presidents = [...vpVotes.values()].sort((a,b) => lexical(a.name,b.name));
  const axes = components.map((component,index) =>
    axisDetails(data, component, orientation.mode === "aligned" ? null : fit.stability[index]));
  return {...response, axes, members, vice_presidents, alignment:orientation, congress,
    fitted:people.length, excluded:original[0] - bills.length, members_excluded:original[1] - people.length};
}
