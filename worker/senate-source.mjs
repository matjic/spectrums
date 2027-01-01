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
// If both formats are denied, use a complete, session-specific DataDawn index.
export async function senateSource(year, allowEmpty, request = fetch) {
  const url = senateIndexUrl(year);
  const read = source => request(source, {
    headers: {"User-Agent": "spectrums/0.1 (+https://spectrums.matj.io/)"},
    cache: "no-store", signal: AbortSignal.timeout(17_000),
  });
  const response = await read(url);
  if (allowEmpty && response.status === 404) return {indexed: 0, highest: 0, source: url};
  if (response.status === 403) {
    const source = url.replace(/\.xml$/, ".htm");
    const page = await read(source);
    if (page.status === 403) {
      const {congress, session} = congressSession(year);
      const source = "https://regs.datadawn.org/openregs/roll_call_votes.json" +
        `?congress=${congress}&chamber=senate&session=${session}&_size=max&_shape=objects&_col=date`;
      const index = await read(source);
      if (!index.ok) throw new Error(`HTTP ${index.status} from DataDawn after Senate 403`);
      const data = await index.json();
      if (data.truncated !== false || data.next !== null || !Array.isArray(data.rows) ||
          !data.rows.length || data.filtered_table_rows_count !== data.rows.length) {
        throw new Error("Incomplete DataDawn Senate index");
      }
      const rolls = new Set();
      for (const row of data.rows) {
        const n = row.roll_call_number;
        if (row.congress !== congress || row.session !== session || row.chamber !== "senate" ||
            !Number.isSafeInteger(n) || n < 1 || n > data.rows.length || rolls.has(n)) {
          throw new Error("Unexpected DataDawn Senate roll");
        }
        rolls.add(n);
      }
      return {indexed: rolls.size, highest: rolls.size, source};
    }
    if (!page.ok) throw new Error(`HTTP ${page.status} from ${source} after XML 403`);
    return {...parseSenatePage(await page.text(), year), source};
  }
  if (!response.ok) throw new Error(`HTTP ${response.status} from ${url}`);
  return {...parseSenateIndex(await response.text(), year, allowEmpty), source: url};
}
