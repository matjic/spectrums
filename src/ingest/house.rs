use std::collections::{HashMap, HashSet};

use anyhow::{Context, Result, bail, ensure};
use chrono::{Datelike, NaiveDate};
use quick_xml::{Reader, events::Event};
use serde::Deserialize;

use super::{Cast, Roll};

#[derive(Deserialize)]
#[serde(rename_all = "kebab-case")]
struct RollCall {
    vote_metadata: Metadata,
    vote_data: VoteData,
}

#[derive(Deserialize)]
#[serde(rename_all = "kebab-case")]
struct Metadata {
    congress: i32,
    session: String,
    #[serde(alias = "committee")]
    chamber: String,
    rollcall_num: i32,
    legis_num: Option<String>,
    vote_question: String,
    amendment_num: Option<String>,
    amendment_author: Option<String>,
    vote_result: String,
    action_date: String,
    vote_desc: Option<String>,
    vote_totals: VoteTotals,
}

#[derive(Deserialize)]
#[serde(rename_all = "kebab-case")]
struct VoteTotals {
    totals_by_vote: Option<Tally>,
    #[serde(default)]
    totals_by_candidate: Vec<CandidateTally>,
}

#[derive(Deserialize)]
#[serde(rename_all = "kebab-case")]
struct CandidateTally {
    candidate: String,
    candidate_total: usize,
}

impl VoteTotals {
    fn validate(&self, casts: &[Cast]) -> Result<()> {
        if let Some(tally) = &self.totals_by_vote {
            ensure!(
                self.totals_by_candidate.is_empty(),
                "mixed House tally formats"
            );
            let mut counts = [0; 4];
            for cast in casts {
                let index = match cast.choice.as_str() {
                    "Aye" | "Yea" => 0,
                    "No" | "Nay" => 1,
                    "Present" => 2,
                    "Not Voting" => 3,
                    _ => bail!(
                        "unexpected recorded vote {:?} for {}",
                        cast.choice,
                        cast.source_id
                    ),
                };
                counts[index] += 1;
            }
            let expected = [
                tally.yea_total,
                tally.nay_total,
                tally.present_total,
                tally.not_voting_total,
            ];
            ensure!(
                counts == expected,
                "reported tally {expected:?} does not match recorded votes {counts:?}"
            );
            return Ok(());
        }

        ensure!(!self.totals_by_candidate.is_empty(), "missing House tally");
        let mut remaining = HashMap::new();
        for tally in &self.totals_by_candidate {
            let choice = tally.candidate.trim();
            ensure!(
                !choice.is_empty() && remaining.insert(choice, tally.candidate_total).is_none(),
                "missing or duplicate candidate tally label {choice:?}"
            );
        }
        for cast in casts {
            let count = remaining
                .get_mut(cast.choice.as_str())
                .filter(|count| **count > 0)
                .with_context(|| {
                    format!(
                        "unexpected recorded vote {:?} for {}",
                        cast.choice, cast.source_id
                    )
                })?;
            *count -= 1;
        }
        ensure!(
            remaining.values().all(|count| *count == 0),
            "reported candidate tally does not match recorded votes"
        );
        Ok(())
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "kebab-case")]
struct Tally {
    yea_total: usize,
    nay_total: usize,
    present_total: usize,
    not_voting_total: usize,
}

#[derive(Deserialize)]
struct VoteData {
    #[serde(rename = "recorded-vote")]
    recorded_votes: Vec<RecordedVote>,
}

#[derive(Deserialize)]
struct RecordedVote {
    legislator: Legislator,
    vote: String,
}

#[derive(Deserialize)]
struct Legislator {
    #[serde(default, rename = "@name-id")]
    id: String,
    #[serde(rename = "$text")]
    name: String,
    #[serde(rename = "@party")]
    party: String,
    #[serde(rename = "@state")]
    state: String,
}

pub fn parse(bytes: &[u8], year: i32, number: i32) -> Result<Roll> {
    parse_roll(bytes, year, number).with_context(|| format!("House roll {year}/{number}"))
}

fn parse_roll(bytes: &[u8], year: i32, number: i32) -> Result<Roll> {
    let mut reader = Reader::from_reader(bytes);
    reader.config_mut().trim_text(true);
    loop {
        match reader.read_event()? {
            Event::Decl(_) | Event::Comment(_) | Event::PI(_) | Event::DocType(_) => continue,
            Event::Start(root) if root.name().as_ref() == b"rollcall-vote" => break,
            _ => bail!("expected a rollcall-vote document"),
        }
    }
    let record: RollCall = quick_xml::de::from_reader(bytes).context("invalid House vote XML")?;
    let metadata = record.vote_metadata;
    ensure!(
        metadata.chamber.trim() == "U.S. House of Representatives",
        "unexpected chamber {:?}",
        metadata.chamber
    );
    ensure!(
        number > 0 && metadata.rollcall_num == number,
        "expected roll number {number}, found {}",
        metadata.rollcall_num
    );

    let date = NaiveDate::parse_from_str(metadata.action_date.trim(), "%d-%b-%Y")
        .context("invalid House action date")?;
    ensure!(
        date.year() == year || (date.year() == year + 1 && date.ordinal() <= 3 && year % 2 == 0),
        "action date {date} falls outside {year}"
    );

    let session = match metadata.session.trim() {
        "1st" => 1,
        "2nd" => 2,
        _ => bail!("unexpected session {:?}", metadata.session),
    };
    ensure!(
        metadata.congress > 0,
        "invalid Congress {}",
        metadata.congress
    );
    let first_year = 1787_i64 + 2 * i64::from(metadata.congress);
    ensure!(
        first_year + session as i64 - 1 == i64::from(year),
        "session does not match index year"
    );
    let date_year = i64::from(date.year());
    // An outgoing Congress can still vote before the new Congress takes office on January 3.
    let valid_session = match session {
        1 => date_year == first_year && date.ordinal() >= 3,
        _ => date_year == first_year + 1 || (date_year == first_year + 2 && date.ordinal() <= 3),
    };
    ensure!(
        valid_session,
        "Congress {} session {session} does not match action date {date}",
        metadata.congress
    );
    ensure!(
        !metadata.vote_question.trim().is_empty() && !metadata.vote_result.trim().is_empty(),
        "missing vote question or result"
    );

    let mut ids = HashSet::new();
    let mut casts = Vec::with_capacity(record.vote_data.recorded_votes.len());
    for RecordedVote { legislator, vote } in record.vote_data.recorded_votes {
        let source_id = if metadata.congress == 107 && legislator.id.trim().is_empty() {
            super::legacy::lookup(&legislator.name, &legislator.state, date)?
        } else {
            legislator.id.trim()
        };
        ensure!(
            !source_id.is_empty() && ids.insert(source_id.to_owned()),
            "missing or duplicate legislator ID {source_id:?}"
        );
        let choice = vote.trim();
        casts.push(Cast {
            source_id: source_id.to_owned(),
            name: legislator.name,
            party: legislator.party,
            state: legislator.state,
            choice: choice.to_owned(),
        });
    }
    if (year, number) == (2003, 2) {
        // The Congressional Record lists Brown-Waite under Hastert. See data/tally-notes.md.
        for cast in &mut casts {
            if cast.source_id == "B001247" && cast.choice == "Pelosi" {
                cast.choice = "Hastert".into();
            }
        }
    }
    metadata.vote_totals.validate(&casts)?;

    Ok(Roll {
        chamber: "house".into(),
        congress: metadata.congress,
        session,
        number,
        date: date.to_string(),
        question: metadata.vote_question,
        result: metadata.vote_result,
        measure: nonempty(metadata.legis_num),
        amendment: nonempty(metadata.amendment_num).or_else(|| nonempty(metadata.amendment_author)),
        description: nonempty(metadata.vote_desc),
        casts,
    })
}

fn nonempty(value: Option<String>) -> Option<String> {
    value.filter(|text| !text.trim().is_empty())
}

#[cfg(test)]
mod tests {
    use super::parse;

    const AMENDMENT: &str = include_str!("../../data/roll114.xml");
    const PASSAGE: &str = include_str!("../../data/roll119.xml");

    #[test]
    fn parses_embedded_clerk_rolls() {
        let amendment = parse(AMENDMENT.as_bytes(), 2024, 114).unwrap();
        assert_eq!(amendment.chamber, "house");
        assert_eq!(amendment.date, "2024-04-12");
        assert_eq!(amendment.amendment.as_deref(), Some("1"));
        assert_eq!(amendment.description, None);
        assert_eq!(amendment.casts[0].choice, "Aye");
        assert_eq!(amendment.casts.len(), 437);

        let passage = parse(PASSAGE.as_bytes(), 2024, 119).unwrap();
        assert_eq!(passage.amendment, None);
        assert_eq!(passage.casts.len(), 431);
    }

    #[test]
    fn accepts_yea_nay_and_absent_optional_fields() {
        let xml = AMENDMENT
            .replace("<vote>Aye</vote>", "<vote>Yea</vote>")
            .replace("<vote>No</vote>", "<vote>Nay</vote>")
            .replace("<legis-num>H R 7888</legis-num>", "")
            .replace("<amendment-num>1</amendment-num>", "")
            .replace(
                "<amendment-author>Biggs of Arizona Amendment No. 1</amendment-author>",
                "",
            )
            .replace("<vote-desc></vote-desc>", "");
        let roll = parse(xml.as_bytes(), 2024, 114).unwrap();
        assert_eq!(roll.measure, None);
        assert_eq!(roll.amendment, None);
        assert_eq!(roll.description, None);
        assert_eq!(roll.casts[0].choice, "Yea");
        assert_eq!(roll.casts[1].choice, "Nay");
    }

    #[test]
    fn accepts_opening_day_quorum_roll_without_binary_votes() {
        let xml = r#"<rollcall-vote>
          <vote-metadata>
            <congress>120</congress><session>1st</session>
            <chamber>U.S. House of Representatives</chamber><rollcall-num>1</rollcall-num>
            <vote-question>Call of the House</vote-question><vote-result>Quorum</vote-result>
            <action-date>3-Jan-2027</action-date>
            <vote-totals><totals-by-vote>
              <yea-total>0</yea-total><nay-total>0</nay-total>
              <present-total>1</present-total><not-voting-total>0</not-voting-total>
            </totals-by-vote></vote-totals>
          </vote-metadata>
          <vote-data><recorded-vote>
            <legislator name-id="R000001" party="D" state="NY">Rivera</legislator>
            <vote>Present</vote>
          </recorded-vote></vote-data>
        </rollcall-vote>"#;
        let roll = parse(xml.as_bytes(), 2027, 1).unwrap();
        assert_eq!((roll.congress, roll.session, roll.number), (120, 1, 1));
        assert_eq!(roll.casts[0].choice, "Present");
        assert!(parse(xml.as_bytes(), 2026, 1).is_err());
    }

    #[test]
    fn validates_candidate_tallies() {
        let xml = r#"<rollcall-vote>
          <vote-metadata>
            <congress>119</congress><session>1st</session>
            <chamber>U.S. House of Representatives</chamber><rollcall-num>2</rollcall-num>
            <vote-question>Election of the Speaker</vote-question><vote-result>Rivera (NY)</vote-result>
            <action-date>3-Jan-2025</action-date>
            <vote-totals>
              <totals-by-candidate><candidate>Rivera (NY)</candidate><candidate-total>1</candidate-total></totals-by-candidate>
              <totals-by-candidate><candidate>Not Voting</candidate><candidate-total>0</candidate-total></totals-by-candidate>
            </vote-totals>
          </vote-metadata>
          <vote-data><recorded-vote>
            <legislator name-id="R000001" party="D" state="NY">Rivera</legislator>
            <vote>Rivera (NY)</vote>
          </recorded-vote></vote-data>
        </rollcall-vote>"#;
        let roll = parse(xml.as_bytes(), 2025, 2).unwrap();
        assert_eq!(roll.casts[0].choice, "Rivera (NY)");
        for (before, after) in [
            ("<candidate-total>1", "<candidate-total>2"),
            ("<vote>Rivera (NY)", "<vote>Jackson"),
            ("<candidate>Not Voting", "<candidate>Rivera (NY)"),
        ] {
            let invalid = xml.replace(before, after);
            assert!(parse(invalid.as_bytes(), 2025, 2).is_err(), "{before}");
        }
    }

    #[test]
    fn corrects_brown_waite_speaker_vote_from_the_congressional_record() {
        let xml = r#"<rollcall-vote>
          <vote-metadata>
            <congress>108</congress><session>1st</session>
            <chamber>U.S. House of Representatives</chamber><rollcall-num>2</rollcall-num>
            <vote-question>Election of the Speaker</vote-question><vote-result>Hastert</vote-result>
            <action-date>7-JAN-2003</action-date>
            <vote-totals>
              <totals-by-candidate><candidate>Hastert</candidate><candidate-total>1</candidate-total></totals-by-candidate>
              <totals-by-candidate><candidate>Pelosi</candidate><candidate-total>0</candidate-total></totals-by-candidate>
            </vote-totals>
          </vote-metadata>
          <vote-data><recorded-vote>
            <legislator name-id="B001247" party="R" state="FL">Brown-Waite, Ginny</legislator>
            <vote>Pelosi</vote>
          </recorded-vote></vote-data>
        </rollcall-vote>"#;
        let roll = parse(xml.as_bytes(), 2003, 2).unwrap();
        assert_eq!(roll.casts[0].choice, "Hastert");

        let changed_id = xml.replace("B001247", "B001248");
        assert!(parse(changed_id.as_bytes(), 2003, 2).is_err());
        let different_roll = xml.replace("<rollcall-num>2", "<rollcall-num>3");
        assert!(parse(different_roll.as_bytes(), 2003, 3).is_err());
    }

    #[test]
    fn rejects_inconsistent_clerk_rolls() {
        assert!(parse(AMENDMENT.as_bytes(), 2025, 114).is_err());
        assert!(parse(AMENDMENT.as_bytes(), 2024, 115).is_err());
        for (before, after) in [
            ("rollcall-vote", "other"),
            ("U.S. House of Representatives", "U.S. Senate"),
            ("<congress>118</congress>", "<congress>119</congress>"),
            ("<session>2nd</session>", "<session>1st</session>"),
            ("12-Apr-2024", "31-Apr-2024"),
            ("<yea-total>212</yea-total>", "<yea-total>211</yea-total>"),
            ("A000055", "A000370"),
            ("<vote>Aye</vote>", "<vote>Unknown</vote>"),
        ] {
            let xml = AMENDMENT.replace(before, after);
            assert!(parse(xml.as_bytes(), 2024, 114).is_err(), "{before}");
        }
    }
}
