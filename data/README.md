# April 2024 House Section 702 evidence

This snapshot covers two U.S. House roll calls on H.R. 7888 in the 118th Congress, second session, and selected statements about the Section 702 warrant debate.

## Roll calls

The Office of the Clerk, U.S. House of Representatives, published both XML files. The files were retrieved on December 18, 2026 (UTC) and retained as downloaded. The SHA-256 digests apply to the original bytes, including line endings.

| File | April 12, 2024 vote | SHA-256 |
| --- | --- | --- |
| [roll114.xml](https://clerk.house.gov/evs/2024/roll114.xml) | Biggs of Arizona Amendment No. 1, failed | `059cc3bc91fb2d6169fc99b61d37986358fc54429b9fa1cb3816fd326994670b` |
| [roll119.xml](https://clerk.house.gov/evs/2024/roll119.xml) | Final passage of H.R. 7888, passed | `c2c47caa42b7840b55a8e22f92179406bdbb6b5f0f5aaa88f783134484a09e84` |

`section702-members.csv` is the roll-call roster joined by Bioguide ID to the
Spectrums member archive. It carries the full names from the archive's
[Congress Legislators sources](https://github.com/unitedstates/congress-legislators)
and the jurisdiction of each member's House term on April 12, 2024. The
download retains the original Clerk labels alongside the roster names.

## Statement evidence

- `floor.csv` contains fifteen manually selected speaker turns from the April 12 House proceedings, published in the Congressional Record and accessed through GovInfo. [Congressional Record granule](https://www.govinfo.gov/content/pkg/CREC-2024-04-12/html/CREC-2024-04-12-pt1-PgH2328.htm)
- `office.csv` contains two attributed statements from a single March 18 release published by Rep. Pramila Jayapal’s office. The release also describes the bipartisan letter that Jayapal and Biggs co-led. [Office release](https://jayapal.house.gov/2024/03/18/jayapal-biggs-hoyle-armstrong-lead-bipartisan-letter-urging-fisa-702-standalone-bill-and-privacy-votes/)

For each row, the cited speaker turn or office statement was read in context and summarized in project-authored wording. The CSV records the named speaker, date, member ID from the Clerk records, and a page or passage locator with a source URL. The selection illustrates arguments on the warrant proposal and covers only the listed statements. Refer to each roll call for a member’s recorded vote on that question.

Reuse review is limited to this snapshot. The CSVs provide summaries and source locators. Review the rights and terms of the specific source material before reproducing excerpts, full pages, or attachments. [GovInfo policies](https://www.govinfo.gov/about/policies)

### Spectrum vote attribution

- `sponsors.csv` matches the 107th–119th Congress passage bills by Congress, measure type and number. Sponsor IDs come from the [bill archives](../docs/ingestion.md) (ProPublica sponsor objects and GovInfo BILLSTATUS bill-level sponsors). Names and party affiliations use the [congress-legislators](https://github.com/unitedstates/congress-legislators) roster at introduction. H.R. 558 in the 107th uses the original sponsor record for Patrick J. Toomey.
- `movers.csv` uses House vote year and roll. The bill’s floor actions identify the member moving to commit or recommit. When a vote is postponed, match the motion type and bill, then check the vote date and roll number in the action history. Names are resolved against the House roster on the vote date, using state or given name where needed. [House proceedings, February 11, 2026](https://www.govinfo.gov/content/pkg/CREC-2026-02-11/pdf/CREC-2026-02-11-house.pdf#page=29) identify Morelle’s motion and the House version of S. 1383.
- Both files are bundled snapshots. Update them when adding new rolls. The name on a passage vote is the original bill sponsor, who may differ from the author of a later substitute.

### House amendment descriptions

`house-amendments.csv` is embedded at build time. It matches House votes to [GovInfo BILLSTATUS](https://www.govinfo.gov/bulkdata/BILLSTATUS) by parent measure, Congress, session and roll number. The amendment number in this file is the national H.Amdt. number used by Congress.gov. The Clerk’s sequence and numbers in Rules Committee reports can differ. The sponsor is the one in the amendment record. Descriptions use the official description or purpose with introductory boilerplate removed where possible. Some refer to section numbers or groups of amendments.

To refresh, download the relevant ZIPs named `BILLSTATUS-{congress}-{kind}.zip` from `https://www.govinfo.gov/bulkdata/BILLSTATUS/{congress}/{kind}/` for Congresses 108 onward. With the local rolls and bill links imported, run from the project root under Bash with pipefail enabled.

```bash
set -o pipefail
psql "$DATABASE_URL" -X --csv -t -c "$(python3 scripts/house_amendments.py --sql)" |
  python3 scripts/house_amendments.py /path/to/zips > /tmp/house-amendments.csv &&
  cp /tmp/house-amendments.csv data/house-amendments.csv
```

The generator accepts a roll reference in the final action text only when both date and outcome match. Reviewed wording and three additional bill-level matches live in [amendments.rs](../src/spectrum/amendments.rs). For H.R. 2847 in 2009, the bill actions identify Nadler’s A007 on roll 394, a separate House vote on the same amendment as roll 357. The [Congressional Record](https://www.govinfo.gov/link/crec/155/H/7017#page=38) gives the text for roll 406. The 107th Congress uses a separate, curated index in `house-amendments-107.csv`. Each row identifies the House roll, parent measure, author, and date of the [Congressional Record Daily Digest](https://www.govinfo.gov/app/collection/crec). A legislative day may run past midnight. Descriptions are adapted from the digest and the floor debate for 2001 roll 441. Author names use House Clerk and digest attributions matched to the 107th Congress roster. The card links to the corresponding legislative day and separately to the Clerk vote.

### Resolution sponsors

`resolution-sponsors.csv` covers simple, concurrent, and joint resolutions linked to votes in either chamber. [The generator](../scripts/resolution_sponsors.py) uses the same historical bill archives and congressional rosters as passage sponsors. The [Gephardt rule](https://www.everycrsreport.com/reports/RL31913.html) generated four debt-limit resolutions without an individual sponsor. These have explicit labels in the application. Senate treaty ratification votes have no legislative resolution ID.

```bash
psql "$DATABASE_URL" -XAt -c "SELECT DISTINCT bill_id FROM roll_bills WHERE bill_id ~ '^[0-9]+-[hs](con|j)?res-[0-9]+$'" |
  python3 scripts/resolution_sponsors.py /path/to/zips legislators-current.json legislators-historical.json > /tmp/resolution-sponsors.csv
```

Review the output before replacing `data/resolution-sponsors.csv` and rebuilding.


### 113th Congress floor attributions

The House mover index includes the 103 motions to recommit with instructions and the two concurrence motions on 2014 rolls 558 and 563. Match the motion to the subsequent roll in the parent measure’s BILLSTATUS actions. For 2014 roll 518, Lois Capps offered the motion the day before the vote. The [May 7](https://www.govinfo.gov/content/pkg/CREC-2013-05-07/pdf/CREC-2013-05-07-house.pdf) and [September 30](https://www.govinfo.gov/content/pkg/CREC-2013-09-30/pdf/CREC-2013-09-30-house.pdf) House proceedings identify the previous-question movers on 2013 rolls 132 and 501.

`floor-attributions.csv` uses chamber, calendar year and roll. The [January 29 House proceedings](https://www.govinfo.gov/content/pkg/CREC-2014-01-29/pdf/CREC-2014-01-29-house.pdf) identify the member presenting the farm bill conference report. The 115 direct Senate amendment votes match the name and amendment number in the Senate vote descriptions to the roster on the vote date. The Senate vote descriptions also name the senators raising the appeal and point of order on 2014 rolls 324 and 353. Senate motions and the first signatures on cloture petitions come from the Congressional Record for [July 16](https://www.govinfo.gov/content/pkg/CREC-2013-07-16/pdf/CREC-2013-07-16-senate.pdf), [November 21](https://www.govinfo.gov/content/pkg/CREC-2013-11-21/pdf/CREC-2013-11-21-senate.pdf), [December 19, 2013](https://www.govinfo.gov/content/pkg/CREC-2013-12-19/pdf/CREC-2013-12-19-senate.pdf), [January 14](https://www.govinfo.gov/content/pkg/CREC-2014-01-14/pdf/CREC-2014-01-14-senate.pdf) and [March 5, 2014](https://www.govinfo.gov/content/pkg/CREC-2014-03-05/pdf/CREC-2014-03-05-senate.pdf).
