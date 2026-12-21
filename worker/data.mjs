// Only used by the Cloudflare build. These routes are copied to Workers Static
// Assets. All other public JSON lives in an immutable release on R2.
const root = "https://data.spectrums.matj.io/v1";


export function localAsset(path) {
  return path === "/case.json" || path === "/features.json" ||
    path === "/archive/coverage.json" || path === "/archive/members.json" ||
    path === "/data/topics/presets.json" || path.startsWith("/archive/spectrum/") ||
    /^\/data\/history\/(house|senate)\/passage\/totals\.json$/.test(path) ||
    /^\/maps\/(house|senate)\/passage\/(10[7-9]|11[0-9])\/sign\.json$/.test(path);
}

export function memberRows(table, member, historical) {
  if (!Object.hasOwn(table.members, member)) return null;
  const [header, labels, positions, codes] = table.members[member];
  const rolls = positions.map((pos, i) => ({
    ...table.rolls[pos], ...labels[codes.charCodeAt(i) - 65],
  }));
  return historical ? {...header, rolls} : rolls;
}

export async function dataFetch(input, options) {
  const url = new URL(input, location.origin);
  const path = url.pathname;
  if (url.origin !== location.origin || !path.endsWith(".json") || localAsset(path)) {
    return fetch(input, options);
  }
  const modern = path.match(/^\/archive\/records\/([A-Z]\d{6})\/(\d{4}|undated)\.json$/);
  const historical = path.match(/^\/archive\/historical\/(house|senate)\/(\d+)\/([\w-]+)\.json$/);
  if (!modern && !historical) return fetch(root + path, options);
  const table = modern ? "modern/" + modern[2] : historical[1] + "/" + historical[2];
  const reply = await fetch(root + "/rolls/" + table + ".json", options);
  if (!reply.ok) return reply;
  const rows = memberRows(await reply.json(), modern ? modern[1] : historical[3], !!historical);
  if (!rows) return new Response(null, {status: 404});
  // Our two timeline readers need only status and json(). Avoid serializing
  // and parsing the reconstructed rows a second time.
  return {ok: true, status: 200, json: async () => rows};
}
