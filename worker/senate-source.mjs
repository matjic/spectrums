import {congressSession, parseSenateIndex, senateIndexUrl} from "./refresh-coverage.mjs";

export function parseSenatePage(html, year) {
  const {congress, session} = congressSession(year);
  const title = `Roll Call Votes ${congress}th Congress - ${session === 1 ? "1st" : "2nd"} Session (${year})`;
  const links = html.matchAll(/href="\/legislative\/LIS\/roll_call_votes\/vote(\d+)\/vote_(\d+)_(\d+)_(\d+)\.htm"/g);
  const rolls = new Set();
  for (const [, folder, c, s, number] of links) {
    if (folder !== c + s || Number(c) !== congress || Number(s) !== session || !Number(number)) {
      throw new Error("Unexpected Senate roll link");
    }
    rolls.add(Number(number));
  }
  if (!html.includes(`<h1>${title}</h1>`) || !html.includes("</table>") ||
      !rolls.size || rolls.size !== Math.max(...rolls)) {
    throw new Error(`Incomplete Senate HTML index for ${year}`);
  }
  return {indexed: rolls.size, highest: Math.max(...rolls)};
}

// The scheduled Worker sometimes receives a 403 from the XML endpoint.
// Check the Senate's public table for the same session in that case.
// The ingester still requires the official XML before publication.
export async function senateSource(year, allowEmpty, request = fetch) {
  const url = senateIndexUrl(year);
  const read = source => request(source, {
    headers: {"User-Agent": "spectrums/0.1 (+https://spectrums.matj.io/)"},
    cache: "no-store", signal: AbortSignal.timeout(25_000),
  });
  const response = await read(url);
  if (allowEmpty && response.status === 404) return {indexed: 0, highest: 0, source: url};
  if (response.status === 403) {
    const source = url.replace(/\.xml$/, ".htm");
    const page = await read(source);
    if (!page.ok) throw new Error(`HTTP ${page.status} from ${source} after XML 403`);
    return {...parseSenatePage(await page.text(), year), source};
  }
  if (!response.ok) throw new Error(`HTTP ${response.status} from ${url}`);
  return {...parseSenateIndex(await response.text(), year, allowEmpty), source: url};
}
