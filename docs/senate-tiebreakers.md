# Vice-presidential votes

The [Senate Historical Office chronology](https://www.senate.gov/about/resources/pdf/vice-president-tie-votes-1789-present.pdf) supplies names, dates and counts, including multiple decisions on one date. The [Senate roll index](https://www.senate.gov/legislative/TieVotes.htm) supplies modern roll references and outcomes. The list follows those sources even where other compilations count additional ties.

## Modern roll totals

The `roll_tallies` view counts individual member votes by source version, including independents and members without a resolved roster ID. The separate `party_counts` table covers only the two major parties for party comparisons.

Match a VP decision by Congress, session and roll number. The stored member votes must show a nonzero tie before the VP can add one vote. A conflicting replacement fails inside the ingestion transaction. The spectrum and topic exporter repeat this check for existing records. An ordinary tie stays tied without a recorded VP decision.

For example, on [Senate roll 372](https://www.senate.gov/legislative/LIS/roll_call_votes/vote1191/vote_119_1_00372.htm) in 2025, the senators split 50–50. The spectrum reports `member_tie=50`, `ayes=51` and `noes=50`. Only the senators enter the member matrix.

Migration 0013 reads existing casts directly. No vote reimport is needed. For a local export, run migrations, restart the exporter and [build a fresh static release](static-frontend.md).

The Cloudflare cutover for the 107th–119th Congresses uses a one-time `rebuildTallies` Workflow payload. It restores the active checkpoint, applies migrations and reads the Rust topic export for each chamber and Congress. It checks roll URLs and VP decisions against the published data, then stages changed maps, presets and topic data under a fresh release prefix. It preserves the published projections and member votes. The normal checkpoint and conditional release switch still apply. Daily updates use the regular incremental path.

## Reading the data

In [the CSV](../data/senate-tiebreakers.csv), Congresses 1–106 use [Voteview](https://voteview.com/data) Senate roll numbers, which run across sessions. The session field is empty. Starting with Congress 107 the numbers are official Senate rolls within a session.

Each historical link was checked against a tied Senate tally in HSall_rollcalls.csv. Matching used the date, number of ties and, when necessary, the motion and tally. A blank number preserves a decision without assigning it to a roll. A blank choice means the direction is unresolved. Neither contributes to a projection. A tie alone does not establish that the vice president voted.

For directions, use the vote description, journal or other account of the specific motion. The [compiled chronology with references](https://en.wikipedia.org/wiki/List_of_tie-breaking_votes_cast_by_the_vice_president_of_the_United_States) supplements missing descriptions, especially from 1838 through 1977. Some early decisions can be inferred from subsequent proceedings. For example, the Senate proceeded to passage after tied third-reading votes in the 4th Congress (35 → 37) and the 11th (68 → 75 and 81 → 82). A vote to table or reconsider a measure is distinct from a vote on the measure itself.

## Cross-checks and exceptions

- [Senate history of the vice presidency](https://www.govinfo.gov/content/pkg/CDOC-104sdoc26/html/CDOC-104sdoc26.htm) covers Burr’s two January 1802 judiciary motions, Clinton’s 1806 Armstrong nomination and 1811 bank motion, and Van Buren’s June 2, 1836 vote for a third reading. For the latter, use roll 167. Voteview also attributes a vote to Van Buren on roll 165, but the Senate index records only one that day.
- [Annals of Congress, February 9, 1802](https://upload.wikimedia.org/wikipedia/commons/6/65/The_Debates_and_Proceedings_in_the_Congress_of_the_United_States-_With_an_..._%28IA_debatesandproce24galegoog%29.pdf#page=83) records Burr’s affirmative vote on the Samuel Dexter bill. Voteview dates roll 18 to February 8. Other one-day offsets are Truman’s Taft amendment (79/22) and Bush’s budget vote (99/72). The CSV uses the Senate dates. For Gore’s first vote, use June 25, 1993 from the Senate roll index and Voteview instead of June 24 in the chronology.
- [Hinds’ Precedents, §7032](https://www.govinfo.gov/content/pkg/GPO-HPREC-HINDS-V5/html/GPO-HPREC-HINDS-V5-36.htm) confirms Colfax voted for the Sumner amendment on February 9, 1872. The amended bill then failed.
- For September 15, 1949, use Voteview’s motion descriptions to distinguish Barkley’s Nay on tabling (182) from his Yea on reconsideration (183). On May 2, 1960, Voteview explicitly identifies Nixon’s Yea on roll 300. The secondary chronology instead describes a Nay on an amendment. The Senate lists one decision that day.

## Senate Journal scans

The [Congressional Serial Set](https://www.govinfo.gov/help/sjournal) records individual proceedings, including decisions with no roll call in Voteview. PDF page numbers below refer to the scans.

| Year | Journal and PDF pages | Decisions |
|---|---|---|
| 1819 | [Vol. 13, pp. 174, 242](https://www.govinfo.gov/content/pkg/SERIALSET-00013_00_00/pdf/SERIALSET-00013_00_00.pdf#page=174) | Both motions lost, 18–18 before Tompkins voted. |
| 1824 | [Vol. 88, pp. 425](https://www.govinfo.gov/content/pkg/SERIALSET-00088_00_00/pdf/SERIALSET-00088_00_00.pdf#page=425) | Tompkins voted to insist on the wool tariff provision. |
| 1826 | [Vol. 124, pp. 278, 317](https://www.govinfo.gov/content/pkg/SERIALSET-00124_00_00/pdf/SERIALSET-00124_00_00.pdf#page=278) | Calhoun supported the post road survey and opposed the canal bill’s third reading. |
| 1827 | [Vol. 143, pp. 187, 218, 245](https://www.govinfo.gov/content/pkg/SERIALSET-00143_00_00/pdf/SERIALSET-00143_00_00.pdf#page=187) | Calhoun voted Nay, Yea and Yea, including a vote to table the import bill. |
| 1828 | [Vol. 162, pp. 186, 249, 288, 343, 360, 371, 388–389](https://www.govinfo.gov/content/pkg/SERIALSET-00162_00_00/pdf/SERIALSET-00162_00_00.pdf#page=186) | Both pension decisions on March 21 and the April 30 motion were affirmative. Both blanket tariff amendments failed. |
| 1829 | [Vol. 180, pp. 128, 150](https://www.govinfo.gov/content/pkg/SERIALSET-00180_00_00/pdf/SERIALSET-00180_00_00.pdf#page=128) | Calhoun twice voted against passage of the Winthrop bill. |
| 1832 | [Vol. 211, pp. 139, 256, 274, 406–408, 415–416](https://www.govinfo.gov/content/pkg/SERIALSET-00211_00_00/pdf/SERIALSET-00211_00_00.pdf#page=139) | The February 16 tie concerned the first resolution. Voteview roll 12 covers the second. Calhoun voted Yea on April 25 and May 9, and Nay on all four July tariff ties. |

The [Executive Journal reproduced in the Cherokee Phoenix](https://www.wcu.edu/library/DigitalCollections/CherokeePhoenix/Vol4/no32/executive-journal-page-3-column-2a.html) records the January 1832 vote to table the Van Buren matter. The later vote on confirmation went the other way.

Of 247 pre-2001 entries, 215 link to tied rolls and 208 have both a roll and a direction. Seven linked rolls lack a direction. The other 32 entries have no reliable Voteview link. The Senate chronology determines the count even for identical entries on a single day.
