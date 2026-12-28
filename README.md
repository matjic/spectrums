# Spectrums

Explore how members of the U.S. House and Senate vote together, how those patterns change across Congresses, and which roll calls explain the differences. Spectrums builds a separate map for each chamber and Congress from recorded votes. Party labels help you read the map, but they play no role in calculating positions.

[Run locally](#run-locally) · [Build the static site](docs/static-frontend.md) · [Explore topics](#explore-topics) · [Read the charts](#voting-analysis) · [Data imports](docs/ingestion.md) · [Section 702 case study](#section-702-case-study)

## Run locally

For hosting without a running application server, [export a static release](docs/static-frontend.md) from a populated archive. The public site reads precomputed files and loads a browser worker for custom topics.

Use a stable Rust toolchain supporting edition 2024. The server embeds the browser assets at build time. No JavaScript build step is required. The app links below open on your own machine.

### Try the case study without a database

```sh
cargo run --locked -- serve
```

Open the [homepage](http://127.0.0.1:3000/) and choose **Browse**. This mode includes the April 2024 Section 702 case study, its two House roll calls, selected statements and CSV downloads. Stop the server with Ctrl+C before starting the archive on the same port.

### PostgreSQL archive

For the interactive voting maps, member records and bill search, create a PostgreSQL database and replace the placeholders below. Keep the connection string private. Run these commands from the repository root in the same shell.

```sh
export DATABASE_URL='postgres://USER:PASSWORD@HOST:5432/DBNAME'
cargo run --locked --release -- migrate
cargo run --locked --release -- ingest members
cargo run --locked --release -- sync-votes
cargo run --locked --release -- ingest bills
cargo run --locked --release -- status
cargo run --locked --release -- serve-db
```

This loads votes from **2001 through the current session**, with support through the 120th Congress (2027–2028). The default sync switches to a new Congress at noon Eastern on January 3. The initial sync downloads many files and can be resumed by running `sync-votes` again. Bill ingestion links votes to measures, imports policy areas and subjects, and builds the related-bill index.

- **Already populated?** Set `DATABASE_URL` and run just `cargo run --locked --release -- serve-db`. If you see `Error: NotPresent` at startup, check that you exported `DATABASE_URL` in the shell running Cargo.
- **Want the 1st–106th Congresses?** Follow the [Voteview import and overlap check](docs/ingestion.md#historical-voting-spectrum-17892001) after loading modern votes. This adds historical chamber maps, member votes and history lines back to 1789.
- **Refreshing the archive?** Run `migrate` and `ingest members` before `sync-votes` and `ingest bills`. Check **View coverage** in the [member archive](http://127.0.0.1:3000/archive) for gaps against each session’s last checked index. Restart the server and reload the page to clear cached results.

See the [ingestion guide](docs/ingestion.md) for targeted imports, offline replay, committee records and recovery.

## Explore the archive

| Question | Where to start |
| --- | --- |
| Who voted together? | Open the [House](http://127.0.0.1:3000/archive/spectrum?chamber=house) or [Senate](http://127.0.0.1:3000/archive/spectrum?chamber=senate) spectrum. Move the slider or enter a Congress number. |
| Which votes explain the map? | Scroll to **Which votes move a dot in each direction?** Follow a roll-call link to check the source. |
| How did one member vote over time? | Select a dot or search by name, state or party. Click empty space on the graph to clear the selection. |
| How often did two members agree? | [Compare two members](http://127.0.0.1:3000/archive?member=J000298&peer=A000370) on shared yes/no votes. |
| What other bills use similar language? | [Find related bills](http://127.0.0.1:3000/archive/ideas?bill=118-hr-7888) by title and summary. Similar wording can appear in opposing proposals. |
| How reliable are the patterns? | Explore [House trends](http://127.0.0.1:3000/archive/spectrum/trends) and the [validation study](http://127.0.0.1:3000/archive/spectrum/validation). |

### Explore topics

Start with [health legislation in the 118th House](http://127.0.0.1:3000/archive/spectrum?congress=118&chamber=house&area=Health) or [surveillance and privacy](http://127.0.0.1:3000/archive/spectrum?congress=118&chamber=house&subject=Intelligence+activities%2C+surveillance%2C+classified+information&subject=Right+of+privacy).

1. Open **Explore topics**. Choose a policy area, search for legislative subjects, or combine both.
2. Choose **Match any subject** or **Match all subjects**. If you choose an area, the measure must also belong to that area.
3. Select **Apply topics**. The map and history charts update together. Expand the qualifying roll calls to see the measures, matching tags and source links.
4. Copy the URL to share the selection. Use **Clear** to restore all topics and the full historical timeline.

**Why do the counts differ?** The picker counts distinct measures linked to votes in that chamber and Congress. The graph counts roll calls remaining after the vote-type and minority-share filters. One bill may generate many amendment votes, while a unanimous passage vote drops out entirely.

Tags describe the **linked measure**. An amendment or procedural motion can address a different issue, and votes without a linked measure cannot match. Topic coverage starts in 2001. The [Congressional Research Service vocabulary](https://www.loc.gov/librarians/controlled-vocabularies/) changed in 2009. Matching ignores capitalization but keeps different terms separate, so a gap can reflect a change in indexing.

## Voting analysis

### Which votes count?

The default is **Passage only**. From 2001 onward, Spectrums takes the last passage decision in the chamber for each H.R. or S. bill, including House motions to suspend the rules and pass. Earlier Voteview roll calls count separately. You can also select amendments, resolutions, procedure (including cloture and tabling), nominations, veto overrides and other votes in any combination.

A roll call qualifies when at least 5% of recorded yes/no votes are on the smaller side. The graph needs at least six qualifying roll calls and six members with usable votes. If a selection is too small, try adding vote types or broadening the topic.

### Reading the map

- **Dots** represent members. Nearby dots have similar scores on the two displayed voting patterns. Open circles mark members who voted on fewer than half the included rolls. Members with no usable votes have no coordinates.
- **Axes** come from principal component analysis (PCA). For each roll, Spectrums subtracts the chamber’s yes rate from each yes (1) or no (0). Missing votes contribute zero after centering, which can pull sparse records toward the center. Each axis combines these differences with weights learned from the votes.
- **Vote examples** show which yes votes pull a dot in each direction. A no vote pushes the other way. The axes have no fixed ideological meaning. A cluster of votes on one bill can dominate an axis.
- **Gold diamonds** show vice presidents projected from known Senate tie-breaking votes. They do not influence the fitted axes, member counts or comparisons. Historical Senate pages also list tie-breakers across all vote types, including cases without a matched roll or known direction. See the [source and matching notes](docs/senate-tiebreakers.md) for the 309 bundled tie-breakers through January 14, 2026.

### Reading history

Member and chamber history follow the selected vote types and topics. Select a point to open that Congress, or use the arrow keys and Enter. Axis orientation does not change the history values.

**Member history** shows how often a member voted against the majority of other voters in the chamber or their party. Each comparison excludes the member, missing choices and tied peer votes. Party comparisons use Democrats and Republicans in the modern archive and also include other named Voteview affiliations before 2001. Independents have no party comparison.

**Chamber history** estimates how many distinct voting patterns matter. One dominant split gives a value near 1. Two equally strong, independent splits give a value near 2. The calculation uses all dimensions. For covariance eigenvalues λᵢ, the effective number is (Σλᵢ)² / Σλᵢ². Changes in the agenda, membership and number of qualifying votes can all move the line.

**Voting neighbors** rank cross-party members by agreement on shared yes/no votes. They require Passage only, all topics and a Congress from 2001 onward.

### Comparing axes across Congresses

Each Congress is fitted independently. In the modern archive, the default sign alignment flips each axis to improve agreement among returning members, working outward from the 118th Congress. Original orientation retains the raw signs. Procrustes alignment allows rotations and reflections. All three preserve distances on the map and the combined variance of its two axes.

Fit measures agreement between overlapping scores after alignment. A strong match between adjacent Congresses does not establish continuity across decades. Seven split-half checks test how well scores repeat across subsets of votes. Related votes can appear in both halves. Subject correlations are descriptive and have no adjustment for multiple comparisons.

### Committees, leadership and related bills

Search the [member archive](http://127.0.0.1:3000/archive) by name, state code or Bioguide ID. The year range sets the period for participation, party disagreement and agreement between two members. These rates pool counts across the range. The vote timeline has its own year filter.

Open [a member profile](http://127.0.0.1:3000/archive?member=P000197) and expand **Committees and leadership** to filter assignments by Congress or office. The [bill explorer](http://127.0.0.1:3000/archive/ideas?bill=118-hr-7888) finds similar legislation across Congresses. Opening it from a member’s vote keeps their recorded choices visible. See the [refresh instructions and coverage limits](docs/ingestion.md#committee-and-leadership-history).

### House voting trends

[House voting trends](http://127.0.0.1:3000/archive/spectrum/trends) compares all 13 Congresses in the December 17, 2026 archive snapshot. Switch the passage filter to check how suspension motions affect the analysis. The snapshot is bundled with the server so subsequent imports do not silently change the published findings.

To reproduce with the local archive, run `cargo run --locked -- spectrum-trends > /tmp/house-trends.json` with DATABASE_URL set. The JSON includes the first three components, seven deterministic split-half checks, the three strongest bills by absolute weight on each axis, and a separate unadjusted fit limited to ordinary passage. The subspace statistic averages the two squared cosines of the principal angles between the PC2–PC3 score planes and reports the median across splits. A plane can be stable even if its two axes swap. To refresh the publication, update data/house-trends.json and the date and findings in src/spectrum/trends.html together, run the tests, then rebuild.

### Predictive validation

The [validation study](http://127.0.0.1:3000/archive/spectrum/validation) defaults to passage votes, with an option to include all seven vote types. It uses five balanced roll-call folds and five balanced member folds per chamber and Congress. PCA is fit on the other roll-call folds. Related votes on the same measure may span folds. For a held-out roll call, the other four member folds supply the party yes rates and the calibration sample for a model adding two normalized PCA scores. Independents and missing party groups use the chamber rate. The ridge penalty is 10 on summed squared errors, with predictions clipped to [0,1]. Pooled Brier scores weight each observed vote equally. The test estimates prediction conditional on other votes on the same roll call and full-sample eligibility. Future votes would require a separate forecasting design.

## Section 702 case study

The [warrant vote](http://127.0.0.1:3000/section-702) pairs the April 2024 House warrant amendment with final passage of H.R. 7888. Both server modes use the same embedded roll calls and 17 manually selected statement summaries.

Search by full name, surname, two-letter jurisdiction code or Bioguide ID. Exact jurisdiction codes take priority. Select **Compare with** to [compare Jayapal and Turner](http://127.0.0.1:3000/section-702?member=J000298&compare=T000463#records), or copy a link to your own selection.

The [statement search](http://127.0.0.1:3000/section-702#statements) matches all entered terms across the selected paraphrases, speaker names, identifiers, dates and source locators. Filter by floor remarks or office release. The original documents are linked for verification.

### Research downloads

The page links to [votes.csv](http://127.0.0.1:3000/votes.csv) and [evidence.csv](http://127.0.0.1:3000/evidence.csv). Generate the same UTF-8 files without starting a server.

```sh
cargo run --locked -- export votes > votes.csv
cargo run --locked -- export evidence > evidence.csv
```

- Each vote row is keyed by `roll_id` (chamber, Congress, session, number) and `member_id` (Bioguide). A blank amendment field means final passage in this sample. The `name` and `jurisdiction` columns come from the member roster. The `clerk_name` and `state` columns preserve source labels, including the `XX` code for six members on roll 114 who have no row on roll 119. Keep those missing rows distinct from the explicit choice **Not Voting**.
- Each statement has a unique `event_id`. Use `member_id` to find the speaker's votes. A member may have several statements and several votes. Filter by roll before counting speakers. The summaries are paraphrases with links and passage locators.
- See [source notes and checksums](data/README.md) for coverage and reuse. This snapshot has no automatic updates. Rebuild after changing the fixtures.

### Optional statements

Run `cargo run --locked -- ingest statements` after migrating to check the selected Section 702 paraphrases against GovInfo and the original House office release. Select **All types** to combine statements with imported votes. Filter by year, record type or text and share the resulting URL. For example, [show Jayapal’s floor remarks](http://127.0.0.1:3000/archive?member=J000298&type=Floor+remarks).

## Optional private editorial review

After the [database setup and statement import](docs/ingestion.md), start the review app in a separate terminal with the same database.

```sh
cargo run --locked -- review "Local editor"
```

Open `target/review.html` in a browser. Keep that file private. It contains a random key for the running review server at 127.0.0.1 port 3001. Restarting the command replaces the key. This single-operator setup uses the supplied reviewer name for the audit log. It does not authenticate multiple user identities.

Search the pending list by speaker, page, date or opening words. Existing curated turns are excluded. Review the original Record, adjacent turns, speaker and qualifications. Same-day votes and keyword flags provide context only. Choose a matching House member, enter a paraphrase and confirm the source check to publish to the database archive. A blank queue is never required.

Use **Defer** to save a draft with a private reason, **Reject** to set aside irrelevant material, and **Withdraw** to remove an approved entry. Revisions preserve prior decisions. Changes to the captured source create a fresh review version. The original Section 702 case and embedded CSV downloads remain separate.

### Automatic triage

The private queue prioritizes **Needs review** when there are pending exceptions. Each pending turn has a reason and remains accessible in **All turns**. The rules run on the current text and roster when the queue loads. Opening the queue changes no decisions. Floor imports and the explicit `auto-review` command apply the [automatic screening rules](docs/ingestion.md#floor-candidates-and-selected-statements).

- **Needs review** covers unmatched or ambiguous speakers and warning signs such as quotation, conditional support, hypothetical votes and changes of amendment.
- **Routine remarks** have one plausible roster match and no detected warning signs. This is a lower priority for review, with no guarantee of accurate attribution.
- **Procedural** covers complete turns that match narrow forms of floor business such as yielding time or requesting a recorded vote. An opening yield alone is insufficient.

Run `cargo run --locked -- status` for the current counts. Existing manual decisions retain their own filters. Use the original Record to confirm context before publication. These rules were checked against the April 12 House sample and can miss other speaking conventions.

## Development

Run the Rust, JavaScript and Python tests from the repository root. Node.js is only needed for the JavaScript tests.

```sh
cargo fmt --check
cargo test --locked
node --test tests/*.test.mjs
python3 -m unittest discover -s tests -p 'test_*.py'
```

Rebuild after editing embedded HTML, JavaScript or data fixtures. For project background, see the [product plan](product.md) and [implementation plan](implementation.md).
