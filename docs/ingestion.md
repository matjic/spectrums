# Ingestion quickstart

This page is for operators running the Rust CLI against a private PostgreSQL
database. Set `DATABASE_URL` in the process environment. Keep the value and
its credentials private.

```sh
export DATABASE_URL='postgres://USER:PASSWORD@HOST:5432/DBNAME'
cargo run -- migrate
cargo run -- status
```

`migrate` applies the database migrations. Use `status` to check the database
before and after an ingestion run.

## Automatic sources

Member data comes from the current and historical JSON files published by
[unitedstates.github.io/congress-legislators](https://unitedstates.github.io/congress-legislators/):

```sh
cargo run -- ingest members
```

The member ingest uses terms overlapping `2001-01-03` through `2029-01-03`,
covering the 107th through 120th Congresses. Rerun `ingest members` after migrating to expand an existing roster, even if the upstream files have not changed.

### Sync all indexed votes

After migrating and loading members, use the following commands.

```sh
cargo run --locked -- sync-votes
cargo run --locked -- status
cargo run --locked -- serve-db
```

The default range starts in 2001 and ends in the current session, through 2028. A new Congress starts January 3 at 17:00 UTC in odd years. When the chambers start voting on different dates, sync only the chamber with a published index, for example `sync-votes senate 2027 2027`. Run `ingest members` again when the roster changes. The Cloudflare refresh rejects 120th Congress casts without a matching member term and retries on the next scheduled run.

For 2001–2022 the sync loads pairs of complete sessions from [DataDawn's roll calls](https://regs.datadawn.org/openregs/roll_call_votes) and [member votes](https://regs.datadawn.org/openregs/member_votes). It compares every session's numbers with the [House Clerk](https://clerk.house.gov/Votes) pagination totals and [Senate LIS](https://www.senate.gov/legislative/votes_new.htm) annual roll limits recorded in `src/ingest/bulk.rs`. For a single year without a saved index, an unavailable bulk feed, or later years, it uses official indexes. Official indexes take priority. The sync reuses saved session indexes through 2024. It records the distinct published numbers and check time for each session. A shrinking list cannot silently replace a previous index. Run `sync-votes house` or `sync-votes senate` to restrict discovery to one chamber. For a specific inclusive range, use `sync-votes house 2001 2002`.

Each chamber uses up to four concurrent roll downloads. Each validated roll commits independently. A batch of up to 32 failures gets one slower retry pass. The command reports failures and exits unsuccessfully if a session index fails or any indexed roll remains missing. Rerun to resume. Existing rolls are skipped, including local imports. Use a targeted import or backfill to refresh a corrected roll. No scheduling, statement import or editorial step is required to run a sync.

Open [View coverage in the archive](http://127.0.0.1:3000/archive) for each session's index check date, latest imported roll date and any missing roll numbers. Imported rolls with zero source choices count toward index coverage and are listed separately. These include [vacated House proceedings](../data/tally-notes.md#other-historical-records). A complete index match means every listed roll number has a stored record at that check. It does not establish that the session has ended, all members were present, or all cast identifiers matched the roster.

### Senate 403 fallback

Run `migrate` before using the updated sync. For sessions from 2023 onward,
`sync-votes senate` uses DataDawn only when the corresponding Senate XML
request returns HTTP 403. The session index must be unpaginated, match the
requested Congress and session, contain consecutive roll numbers from 1,
and include all previously indexed rolls. A secondary index can lag the
Senate. Coverage names the source used for the latest index check.

The sync requests only missing votes. A denied vote uses two DataDawn CSVs
for that roll, preserving both in its version snapshot. The importer checks
the official URL, date, tally and unique member IDs, then resolves each
Bioguide ID through the local Senate roster. The archive links to both
sources. DataDawn does not provide a separate amendment number in this feed.
Official XML can replace a fallback record with a targeted command such as
`ingest senate 2026 340`. Routine sync skips already stored votes, including
fallback records. Refresh the affected export after a correction.

The roll 340 test fixtures use the [metadata](https://regs.datadawn.org/openregs/roll_call_votes.csv?congress=119&chamber=senate&session=2&roll_call_number=340&_size=max)
and [individual votes](https://regs.datadawn.org/openregs/member_votes.csv?congress=119&chamber=senate&session=2&roll_call_number=340&_size=max)
for the December 20, 2026 vote, with Unix line endings.

### Historical files

Each bulk import preserves the two raw CSV snapshots. Each derived roll stores their version IDs and the normalized record. A bulk import skips rolls already present. Member timelines link to the archived data and the official XML. The archive lacks some dedicated amendment identifiers. Results from the 107th House use the [historical member lookup](../data/house-107.csv). Senate Bioguide IDs are converted to LIS IDs using the roster.

To replay trusted DataDawn exports locally, place `roll_call_votes-107.csv` and `member_votes-107.csv` in a chamber-specific directory and run `cargo run --locked -- import-bulk house 107 DIRECTORY`. Only use the original, unmodified exports because these records are attributed to DataDawn. Change the file suffix and command together for another Congress from 107 through 117.

### Individual rolls and ranges

Roll-call data is fetched from the official House Clerk and Senate LIS XML
endpoints. A single roll call is identified by chamber, session year, and
roll number:

```sh
cargo run -- ingest house 2023 1
cargo run -- ingest senate 2024 1
cargo run -- ingest house 2025 1
cargo run -- ingest senate 2026 1
```

`YEAR` ranges from `2001` through `2028`. A January vote in the closing days of the outgoing Congress uses the preceding session year, while its timeline shows the actual vote date. `NUMBER` is from `1`
through `9999`. To fetch an inclusive range, use `backfill`:

```sh
# 118th Congress examples
cargo run -- backfill house 2023 1 4
cargo run -- backfill senate 2024 145 154

# 119th Congress examples
cargo run -- backfill house 2025 1 6
cargo run -- backfill senate 2026 1 3
```

The range arguments are inclusive. A source may not publish every number in a
range. An unavailable or absent source record is not evidence that a member
did not vote.

### Filling gaps in vote coverage

Run `cargo run -- fill-gaps` to fetch missing roll numbers from 1 through the highest stored number in each observed session. An optional limit such as `fill-gaps 20` bounds attempts. Sessions alternate within a batch. Each success commits independently. Failures remain visible in the command output, return a nonzero exit status after the batch and can be retried by running it again. Use a full run if repeated errors consume a small limit. Use `backfill` to extend ranges or check for corrections. Zero gaps does not establish a complete session.

## Local XML import

Use `import` when an official XML file has already been downloaded or supplied
for review:

```sh
cargo run -- import house 2024 114 ./data/roll114.xml
cargo run -- import senate 2024 154 ./path/to/roll.xml
```

The chamber, year, and roll number still identify the roll. `PATH` names the
local XML file. Check that a local file came from the appropriate official
source before importing it.

## Re-runs and coverage

The migration, member ingest, single-roll ingest, backfill, and local import
commands are safe to re-run for the same inputs. Re-running reconciles the
same logical records instead of intentionally creating duplicate members or
roll calls.

## Floor candidates and selected statements

For the Section 702 sample, run the following after migrating. Repeat it after rebuilding with revised evidence CSVs.

```sh
cargo run -- ingest statements
```

This fetches the [April 12 House debate](https://www.govinfo.gov/content/pkg/CREC-2024-04-12/html/CREC-2024-04-12-pt1-PgH2328.htm) and the [March 18 office release](https://jayapal.house.gov/2024/03/18/jayapal-biggs-hoyle-armstrong-lead-bipartisan-letter-urging-fisa-702-standalone-bill-and-privacy-votes/). It checks SHA-256 digests of whitespace-normalized HTML inside the Record’s `pre` and release’s `article` elements. A changed block requires checking the original document, attribution and summaries before updating the digests in `src/ingest/statements.rs`.

Every selected floor anchor must match one opening passage with the expected speaker and page. The office checks use the canonical URL, publication date, named paragraph and text anchors. The 17 paraphrases are manually selected. The automated checks do not assess the truth of a statement or infer a position. One transaction publishes the full set with its source versions. A failed verification leaves the prior publication available. The embedded case has its own build-time CSVs.

To collect possible speaker turns separately, specify a House Record date and starting page. Only the standard GovInfo part 1 HTML path and recognizable speaker labels are supported. Coverage can miss split headings, inserted material or unusual labels.

```sh
cargo run -- ingest floor 2024-04-12 H2328
```

This step is independent of vote ingestion. Floor imports automatically screen turns outside the curated set. Run `cargo run -- auto-review` to apply the same screening to existing records or retry machine holds after a roster update. The command preserves prior editor decisions. The April 12 batch in `data/section702-reviews.json` contains 47 AI-reviewed paraphrases and 66 exclusions. Replay checks the source URL, source and turn hashes, and approved member attribution against the dated roster. A mismatch withholds the entry.

For other debates, narrow procedural matches are excluded. A turn with one matching member, at least 45 words, a recognized subject and no detected concerns can publish a labeled source link. Other turns stay private. No inferred positions are published. The rules can miss ambiguity. New semantic summaries require a separate review.

Inspect candidates privately if needed. Each ordinal identifies a parsed turn within one captured version. Check the original context, including quotations, inserted text and intervening amendments, before attributing any turn.

```sql
SELECT v.locator, t.version_id, t.ordinal, t.page, t.speaker, t.body
FROM floor_turns t JOIN sources s USING (version_id)
JOIN source_versions v ON v.id = t.version_id
ORDER BY t.version_id, t.ordinal;

SELECT event_id, member_id, event_date, kind, source_version, turn_ordinal, url
FROM statements ORDER BY event_date, event_id;
```


## Optional smaller sample

For a smaller database, start with a fresh migrated database and import both member files. These commands select 388 rolls across both chambers in the four most recent sessions. The single-roll examples earlier in this guide are optional and can add more records.

```sh
cargo run -- backfill house 2023 1 4
cargo run -- ingest senate 2023 1
cargo run -- backfill house 2024 1 160
cargo run -- backfill senate 2024 1 154
cargo run -- backfill house 2025 1 35
cargo run -- backfill senate 2025 1 30
cargo run -- ingest house 2026 1
cargo run -- backfill senate 2026 1 3
cargo run -- status
cargo run -- serve-db
```

Open [the archive](http://127.0.0.1:3000/archive). The server binds to loopback. The original `serve` command needs no database.

## Version history and recovery

A roll is keyed by chamber, Congress, session and roll number. A roster file is keyed by current or historical. The two roster files publish in one transaction. Each roll commits independently. A failed range stops at the first failure. Retry from the reported roll or rerun the range to check for corrections. There is no scheduled polling.

Each accepted version retains the original bytes, locator, SHA-256, parser version and capture time in PostgreSQL. Allow disk space for changed snapshots. A local file locator is distinct from its upstream URL, even for identical bytes. Importing an older local copy can make that version current. Keep database access private because local paths are recorded. Malformed input fails before publication. Rejected files are not archived automatically.

Use the `members`, `member_terms`, `rolls` and `casts` views for current data. Join a roll to its choices on `version_id`. Join members on `bioguide`. Preserve null matches when counting votes. The roll's `source_id` for each cast is a House Bioguide ID or Senate LIS ID. Older House Clerk files omit identifiers. The [107th House crosswalk](../data/house-107.csv) matches the exact name and state. Dates separate two Pennsylvania representatives listed as Shuster. Unmatched names fail validation. See [tally notes](../data/tally-notes.md) for documented source discrepancies.

```sql
SELECT s.source_key, v.locator, v.sha256, v.captured_at, s.checked_at
FROM sources s JOIN source_versions v ON v.id = s.version_id
ORDER BY s.source_key;

SELECT chamber, congress, session, number, source_id, name, choice
FROM casts WHERE bioguide IS NULL;
```

Run the database integration test against a disposable PostgreSQL database with schema creation privileges. It creates and drops its own test schema.

```sh
TEST_DATABASE_URL="$DATABASE_URL" cargo test --locked -- --ignored
```

## Bill metadata

Run `cargo run --locked -- ingest bills` after loading votes. The importer matches a single explicit measure by Congress, type and number. Nominations, unnumbered items and ambiguous labels stay unlinked. Bill context can describe a later version of the underlying legislation. It does not indicate a member’s position on a specific amendment or procedural question.

The importer reads [ProPublica historical bill archives](https://projects.propublica.org/datastore/#congressional-data-bulk-legislation-bills) for the 107th through 115th Congresses and [GovInfo BILLSTATUS](https://www.govinfo.gov/bulkdata/BILLSTATUS) from the 116th through the current Congress, up to the 120th. Only matched measures are stored. Records include a title, available policy area, subjects and summary, the source locator, check time and SHA-256 of the individual file. Reruns skip existing historical records and refresh the current Congress. The incremental command `sync-bills YEAR` fetches newly linked measures and updates metadata for measures with more recent votes. For offline replay, append a directory containing unmodified historical ZIPs named `spectrums-bills107.zip` through `spectrums-bills115.zip` and the original GovInfo archives named like `BILLSTATUS-118-hr.zip`.

Party counts are computed by source version when a roll is stored. The migration also builds counts for previously imported votes. A peer comparison uses only shared binary votes on the same roll version. Recorded participation includes Present and candidate votes, excludes Not Voting, and makes no assumption about missing rows.

## Committee and leadership history

After migrating and loading members, run the following with the same DATABASE_URL.

```sh
cargo run --locked -- ingest leadership
cargo run --locked -- ingest committees
cargo run --locked -- ingest ideas
cargo run --locked -- status
```

Member imports already refresh leadership. Bill imports already rebuild the related bill index. The standalone leadership and ideas commands reuse the local archive. Committee ingestion fetches public sources over HTTPS and publishes each snapshot transactionally.

- The 107th–111th Congresses use [GovInfo Congressional Directory](https://www.govinfo.gov/app/collection/cdir) member assignment tables. The dates identify directory editions. Some entries describe earlier service. Matching uses the full Congress, name and state qualifiers where available, and documented exceptions checked against the same directory’s committee rosters. Unresolved names are logged and omitted automatically.
- The 112th–118th Congresses use pinned [congress-legislators](https://github.com/unitedstates/congress-legislators) committee and membership files. The displayed date is the membership commit date. For the 119th, the importer uses the current JSON files during that Congress and dates each distinct snapshot by first capture. Before refreshing a later Congress, pin the final 119th roster and update the current Congress guard.
- Snapshots establish what a source reported. They cannot establish exact appointment dates or every midterm change. Later rosters include subcommittees, so total assignments are difficult to compare across periods.
- Leadership combines the two member rosters with sourced additions and corrections in data/leadership-*.csv. Some House dates follow congressional terms. An absent end date means the source supplied none. Whip and caucus posts are incomplete.

## Related bills

The index uses bill titles and available summaries. It counts individual words and adjacent pairs, triples title counts, and keeps up to 64 distinctive TF-IDF features per bill. Only features shared by at least two documents and at most 5% of the full corpus qualify. The explorer returns up to five other bills with positive cosine similarity and shows the strongest shared terms. Weak matches can reflect boilerplate. Opposing proposals can use the same vocabulary. Scores describe wording and do not establish a member’s position, a political axis or policy equivalence.

## Historical voting spectrum, 1789–2001

The Voteview import is a separate historical layer for Congresses 1–106.
Use the three all-Congress exports in the same directory. Download them
together so the roll numbers and member identifiers refer to the same release.
The commands assume the modern archive has already been loaded.

```sh
mkdir -p /tmp/voteview
for table in members rollcalls votes
do
  curl -fL "https://voteview.com/static/data/out/$table/HSall_$table.csv" -o "/tmp/voteview/HSall_$table.csv"
done
cargo run --locked --release -- migrate
cargo run --locked --release --example voteview_overlap -- /tmp/voteview
cargo run --locked --release -- import-voteview /tmp/voteview
```

The overlap audit is read-only. It checks matching chamber, Congress, session,
official number, date and Bioguide identifier. The [per-Congress results](voteview-overlap.tsv)
for the initial backfill cover 25,070 matched roll calls. Among comparable
recorded yeas and nays, 6,707,051 of 6,707,051 House votes matched and
854,072 of 854,097 Senate votes matched. These denominators exclude
unmatched records, named choices and nonbinary votes. The audit checks the
modern overlap only. It cannot independently verify older records.

The importer records the URLs, byte counts and SHA-256 hashes with each
chamber snapshot in `voteview_periods`. It replaces only the historical
snapshots in one transaction. It leaves modern casts, member terms, roll
indexes and votes unchanged. Restart the server and reload the graph after
importing. Reimport when changing the historical fitting rules because the
per-Congress alignment references are computed during import.

The [Voteview codebook](https://voteview.com/articles/data_help_votes)
distinguishes votes actually cast (1 and 6) from paired and announced
positions, present and not voting. The graph uses only 1 and 6. Historical
member pages retain the other recorded positions. Legislators are matched
by Bioguide ID where possible, with an ICPSR fallback. A switch in party can
create multiple Voteview identifiers for a single legislator. The importer
keeps the party attached to each vote. No Voteview ideology scores or
probabilities enter the fit.

Each historical roll counts individually. Type labels use the question,
measure and action description when available. Ambiguous items go to Other.
Both eras use all recorded yes and no votes when applying the 5% minority rule.
Everyone with any usable vote contributes to the fit. Open circles mark members
with votes on fewer than half of the included roll calls. The
106th Congress anchors the historical orientation, separate from the modern
118th anchor. Earlier periods align to the next Congress using shared fitted
members. Historical subsets align to the same period's all-types result.
Do not interpret a long chain of local alignments as a continuous ideological scale.
