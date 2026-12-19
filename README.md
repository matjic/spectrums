# Spectrums

Explore the April 2024 House debate over Section 702. This local Rust prototype pairs the warrant amendment with the separate vote on final passage of H.R. 7888. The two official roll calls and seventeen manually selected statement summaries are embedded at build time.

## Run locally

Use a stable Rust toolchain supporting edition 2024.

```sh
cargo test --locked
cargo run --locked -- serve
```

Open the [Spectrums homepage](http://127.0.0.1:3000/) and use **Browse** to choose a tool. The standalone server includes the [Section 702 case](http://127.0.0.1:3000/section-702) and its data. The database server also includes the full archive. Open a [member record](http://127.0.0.1:3000/section-702?member=B001302). Search by surname, two-letter jurisdiction code, or Bioguide ID. Exact jurisdiction codes take priority. Only the fifteen featured speakers have full names. Member selection updates the URL.

Use **Compare with** to see the two roll calls side by side. [Compare Jayapal and Turner](http://127.0.0.1:3000/section-702?member=J000298&compare=T000463#records) or copy a link to your own selection. Links point to the local server.

The [statement search](http://127.0.0.1:3000/section-702#statements) matches all entered terms across the selected paraphrases, speaker names, identifiers, dates and source locators. Filter by floor remarks or office release. The original documents are linked for verification.

Run `node --test tests/records.test.mjs` for the browser data helpers. The server needs no JavaScript build step.

## Research downloads

The page links to [votes.csv](http://127.0.0.1:3000/votes.csv) and [evidence.csv](http://127.0.0.1:3000/evidence.csv). Generate the same UTF-8 files without starting a server.

```sh
cargo run --locked -- export votes > votes.csv
cargo run --locked -- export evidence > evidence.csv
```

- Each vote row is keyed by `roll_id` (chamber, Congress, session, number) and `member_id` (Bioguide). A blank amendment field means final passage in this sample. The Clerk lists six members on roll 114 with state XX who have no row on roll 119. Keep those missing rows distinct from the explicit choice **Not Voting**.
- Each statement has a unique `event_id`. Use `member_id` to find the speaker's votes. A member may have several statements and several votes. Filter by roll before counting speakers. The summaries are paraphrases with links and passage locators.
- See [source notes and checksums](data/README.md) for coverage and reuse. This snapshot has no automatic updates. Rebuild after changing the fixtures.

The [product plan](product.md) and [implementation plan](implementation.md) describe the broader pilot, including ingestion, editorial review and persistent storage.

## PostgreSQL archive

Use the [ingestion quickstart](docs/ingestion.md) to load the 2001–2026 member roster and House and Senate roll calls. Run `cargo run --locked -- serve-db` with the same `DATABASE_URL` to open the [member archive](http://127.0.0.1:3000/archive). It reads current PostgreSQL records on request. The standalone Section 702 case and its CSVs remain tied to their checked-in sources.

Search members by full name, state code or Bioguide ID. Select a member to see terms and source-linked choices. A member link such as [Tammy Baldwin’s record](http://127.0.0.1:3000/archive?member=B001230) opens the corresponding local record.

Votes load by default. Search official questions, descriptions, measures, or roll numbers. After migrating, run `cargo run --locked -- sync-votes` to discover and import missing votes across the 107th through 119th Congresses. **View coverage** compares each session against its official index or a DataDawn archive snapshot checked against the published session totals. A later vote can appear after the check. Rerunning the command picks up new roll numbers and retries gaps. No speech imports or editorial actions are needed.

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

## Voting analysis

After migrating and loading the roster and votes, run `cargo run --locked -- ingest bills` with the same database. The [archive](http://127.0.0.1:3000/archive) shows annual participation, votes against the majority of a member’s other party colleagues, and [agreement between two members](http://127.0.0.1:3000/archive?member=J000298&peer=A000370). The year range applies to the metrics. The timeline has its own year filter. Rates over a range use the pooled counts. Party comparisons exclude ties, nonbinary choices and parties other than Democrats and Republicans.

The [House](http://127.0.0.1:3000/archive/spectrum) and [Senate](http://127.0.0.1:3000/archive/spectrum?chamber=senate) spectra cover the 1st through 119th Congresses with the [historical Voteview backfill](docs/ingestion.md#historical-voting-spectrum-17892001). Use the slider or jump to the [first House](http://127.0.0.1:3000/archive/spectrum?congress=1) or [first Senate](http://127.0.0.1:3000/archive/spectrum?chamber=senate&congress=1). Select a historical member to browse their recorded votes. The modern archive, group overlays, neighbor comparisons and validation study cover Congresses 107–119.

Each chamber is fitted separately. The explorer starts with Passage only unless the URL specifies a vote selection. From 2001 onward the Passage only preset uses the latest qualifying passage vote per H.R. or S. bill. House passage includes suspension motions. The graph subtracts the chamber yes rate on each bill for every affiliation and fills missing deviations with zero. Party labels are excluded from the fit. The PCA loadings are estimated from voting patterns without manual bill weights. It refits on seven pairs of bill halves to check score stability. The axes describe variation relative to the chamber mean. They cannot directly measure motives or establish ideological labels. Bill subject correlations are descriptive, with overlapping tags and no adjustment for multiple comparisons. The browser caches 48 views and preloads adjacent periods after the slider settles. The server retains passage projections and up to 32 recent custom selections. Restart and reload after updating the archive.

In the modern archive, the default sign-aligned view flips each axis independently to maximize the agreement of returning members’ scores with the adjacent Congress toward the 118th. Raw PCA retains the original signs. Procrustes alignment permits rotations and reflections through the origin. Each view preserves pairwise distances and combined two-axis variance. Bill weights and subject correlations use the displayed axes. Fit reports the normalized dot product of the overlapping scores after alignment. A strong fit in one pair says little about continuity across a chain of Congresses.

**Explore topics** on the [spectrum page](http://127.0.0.1:3000/archive/spectrum?congress=118&chamber=house&area=Health) filters by congressional policy area and legislative subjects. Select any or all of the chosen subjects within the area. Shared links use `area`, repeated `subject` parameters and optional `match=all`. The picker counts distinct linked measures in the selected chamber and Congress before applying vote types and the minority threshold. Expand the qualifying roll calls to inspect each match. Tags describe the measure as a whole, so an amendment or motion may address a different issue. Unlinked votes cannot match.

Topic graphs and history cover the 107th–119th Congresses. The [CRS vocabulary](https://www.loc.gov/librarians/controlled-vocabularies/) changed in 2009. Matching ignores capitalization but keeps different terms separate. Clear the topic filter for earlier periods and voting neighbors. Validation covers all topics.

With all topics selected, the history lines span the 1st through 119th Congresses and follow the selected vote types in both chambers. Each combination uses the same qualifying roll calls as the spectrum. Axis orientation does not affect these measures. Select a point to open a Congress, or use the arrow keys and Enter. Gaps mark missing comparisons. The member charts track disagreement with other eligible voters in the chamber and separately with other members of the same party. The two comparisons exclude the member, tied peer votes and missing choices. Party comparisons use recorded Democrats and Republicans and, before 2001, other named Voteview affiliations. Independents are excluded from party comparisons. The charts also show the effective number of dimensions (the participation ratio of the selected model’s covariance eigenvalues). Each Congress is fitted independently. Changing bills, sample sizes and member coverage all affect these comparisons. Cross-party neighbors are ranked by agreement on shared yes/no votes. Committee and leadership highlights use the archive sources. Caucus highlights use selected published House rosters for the 118th and 119th Congresses, with source links in the selector.

### Committees, leadership and related bills

Open [a member profile](http://127.0.0.1:3000/archive?member=P000197) and expand **Committees and leadership** to filter assignments by Congress or office. The [bill explorer](http://127.0.0.1:3000/archive/ideas?bill=118-hr-7888) finds similar legislation across Congresses. Opening it from a member’s vote keeps their recorded choices visible. See the [refresh instructions and coverage limits](docs/ingestion.md#committee-and-leadership-history).

### House voting trends

[House voting trends](http://127.0.0.1:3000/archive/spectrum/trends) compares all 13 Congresses in the December 17, 2026 archive snapshot. Switch the passage filter to check how suspension motions affect the analysis. The snapshot is bundled with the server so subsequent imports do not silently change the published findings.

To reproduce with the local archive, run `cargo run --locked -- spectrum-trends > /tmp/house-trends.json` with DATABASE_URL set. The JSON includes the first three components, seven deterministic split-half checks, the three strongest bills by absolute weight on each axis, and a separate unadjusted fit limited to ordinary passage. The subspace statistic averages the two squared cosines of the principal angles between the PC2–PC3 score planes and reports the median across splits. A plane can be stable even if its two axes swap. To refresh the publication, update data/house-trends.json and the date and findings in src/spectrum/trends.html together, run the tests, then rebuild.

### Predictive validation

The [validation study](http://127.0.0.1:3000/archive/spectrum/validation) defaults to passage votes, with an option to include all seven vote types. It uses five balanced roll-call folds and five balanced member folds per chamber and Congress. PCA is fit on the other roll-call folds. Related votes on the same measure may span folds. For a held-out roll call, the other four member folds supply the party yes rates and the calibration sample for a model adding two normalized PCA scores. Independents and missing party groups use the chamber rate. The ridge penalty is 10 on summed squared errors, with predictions clipped to [0,1]. Pooled Brier scores weight each observed vote equally. The test estimates prediction conditional on other votes on the same roll call and full-sample eligibility. Future votes would require a separate forecasting design.

### Exploring membership and vote types

The [spectrum](http://127.0.0.1:3000/archive/spectrum) uses everyone who cast at least one yes or no vote on a retained roll call. The 5% minority rule counts all actual yes and no votes. There is no participation cutoff for members or roll calls. Open circles indicate fewer than half of the included votes. Members with no usable vote remain searchable without coordinates. Missing votes contribute zero residual, so sparse records may appear near the center.

Vote types are classified from roll-call questions, measures and amendment labels. Modern passage uses the last qualifying decision on each distinct bill. Amendments, resolutions, procedural motions, confirmations, veto overrides and other votes count separately per roll call. Some categories contain few binary choices. All three orientations work on any vote mix. Alignment uses the same vote types in each Congress. Multiple votes on one subject can dominate a component or appear in both halves of the repeatability check. The historical charts and voting neighbors remain based on passage votes.

Gold diamonds mark vice presidents with a known tie-breaking choice on a selected Senate roll. Their separate projections use the fitted senators’ vote means and weights, with zero deviations on all other rolls. They do not affect the axes, member counts or comparisons. The historical Senate view also lists each Congress’s tie-breakers across all vote types, including dates with no linked roll or known direction.

The bundled [tie-breakers](data/senate-tiebreakers.csv) cover 309 Senate-listed votes from 1789 through January 14, 2026. See [sources and matching notes](docs/senate-tiebreakers.md) for gaps, date discrepancies and the change in roll numbering in 2001. Rebuild and restart after updating the CSV. No database import is needed for changes to this file.
