// Match the server's vote centering, orthogonal power iteration, and split diagnostic.
export function voteColumns(bills) {
  return bills.map(({choices}) => {
    let yes = 0;
    let count = 0;
    for (const choice of choices) {
      if (choice !== 0) {
        count++;
        if (choice === 1) yes++;
      }
    }
    const rate = yes / Math.max(1, count);
    return Float64Array.from(choices, choice => choice === 0 ? 0 : Number(choice === 1) - rate);
  });
}

export function dot(a, b) {
  let sum = 0;
  for (let i = 0; i < a.length; i++) sum += a[i] * b[i];
  return sum;
}

function subtract(target, vector, scale) {
  for (let i = 0; i < target.length; i++) target[i] -= scale * vector[i];
}

function normalize(vector) {
  const length = Math.sqrt(dot(vector, vector));
  if (!(length > 1e-10)) throw new InsufficientVariation("insufficient independent variation");
  for (let i = 0; i < vector.length; i++) vector[i] /= length;
}

function project(columns, weights, scores) {
  scores.fill(0);
  for (let i = 0; i < columns.length; i++) subtract(scores, columns[i], -weights[i]);
}

class FitError extends Error {}
class InsufficientVariation extends FitError {}

export function fit(columns, count = 2) {
  const size = columns.length;
  if (size < count) throw new FitError("not enough columns");
  if (count === 0) return [];
  const members = columns[0].length;
  if (columns.some(column => column.length !== members)) {
    throw new FitError("vote columns must have the same length");
  }

  let trace = 0;
  let gram;
  // For wide matrices, apply X'X as X'(Xv) without allocating a Gram matrix.
  if (size > 350) {
    for (const column of columns) trace += dot(column, column);
  } else {
    gram = columns.map(() => new Float64Array(size));
    for (let i = 0; i < size; i++) {
      for (let j = 0; j <= i; j++) {
        const value = dot(columns[i], columns[j]);
        gram[i][j] = value;
        gram[j][i] = value;
      }
      trace += gram[i][i];
    }
  }
  if (!Number.isFinite(trace) || trace <= 0) throw new InsufficientVariation("insufficient independent variation");

  const components = [];
  const projected = new Float64Array(members);
  for (let k = 0; k < count; k++) {
    let weights = Float64Array.from({length: size}, (_, i) => Math.sin(1 + i * 17 + k * 31));
    let next = new Float64Array(size);
    normalize(weights);
    let converged = false;
    for (let iteration = 0; iteration < 1500; iteration++) {
      if (gram) {
        for (let i = 0; i < size; i++) next[i] = dot(gram[i], weights);
      } else {
        project(columns, weights, projected);
        for (let i = 0; i < size; i++) next[i] = dot(columns[i], projected);
      }
      for (const component of components) {
        subtract(next, component.weights, dot(next, component.weights));
      }
      normalize(next);
      const alignment = Math.abs(dot(next, weights));
      const previous = weights;
      weights = next;
      next = previous;
      if (alignment > 1 - 1e-12) {
        converged = true;
        break;
      }
    }
    if (!converged) throw new FitError("PCA failed to converge");

    let largest = 0;
    for (const weight of weights) if (Math.abs(weight) >= Math.abs(largest)) largest = weight;
    if (largest < 0) for (let i = 0; i < size; i++) weights[i] = -weights[i];
    project(columns, weights, projected);
    components.push({weights, scores: projected.slice(), variance: dot(projected, projected) / trace});
  }
  return components;
}

function compareDigests(a, b) {
  for (let i = 0; i < a.length; i++) if (a[i] !== b[i]) return a[i] - b[i];
  return 0;
}

export async function splitStability(bills, columns, checkpoint) {
  const encoder = new TextEncoder();
  const values = [[], []];
  for (let round = 0; round < 7; round++) {
    if (checkpoint) await checkpoint();
    const order = await Promise.all(bills.map(async ({id}, index) => {
      const digest = await crypto.subtle.digest("SHA-256", encoder.encode(round + ":" + id));
      return {index, digest: new Uint8Array(digest)};
    }));
    if (checkpoint) await checkpoint();
    order.sort((a, b) => compareDigests(a.digest, b.digest));
    const halves = [[], []];
    for (let i = 0; i < order.length; i++) halves[i % 2].push(columns[order[i].index]);

    try {
      const [left, right] = halves.map(columns => fit(columns));
      for (let axis = 0; axis < 2; axis++) {
        const x = left[axis].scores;
        const y = right[axis].scores;
        const cosine = Math.abs(dot(x, y)) / Math.sqrt(dot(x, x) * dot(y, y));
        values[axis].push(Math.min(1, cosine));
      }
    } catch (error) {
      if (!(error instanceof FitError)) throw error;
      // A split can fail to provide sufficient independent voting variation.
    }
  }
  return values.map(axis => axis.sort((a, b) => a - b)[Math.floor(axis.length / 2)] ?? null);
}

export function fitTopicAxes(data) {
  const empty = {components: [], columns: []};
  if (data.bills.length < 6 || data.people.length < 6) return empty;
  const columns = voteColumns(data.bills);
  try {
    return {components: fit(columns), columns};
  } catch (error) {
    // Repeated identical splits can meet both size thresholds with only one axis.
    if (error instanceof InsufficientVariation) return empty;
    throw error;
  }
}

export async function fitTopic(data) {
  const {components, columns} = fitTopicAxes(data);
  const stability = components.length ? await splitStability(data.bills, columns) : [null, null];
  return {components, columns, stability};
}
