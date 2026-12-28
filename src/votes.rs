use std::collections::{HashMap, HashSet};

use serde::{Deserialize, Serialize};

const VOTE_DATE: &str = "12-Apr-2024";
const BILL: &str = "H R 7888";

#[derive(Debug, Serialize)]
pub struct Vote {
    pub roll: u16,
    pub question: String,
    pub result: String,
    pub casts: Vec<Cast>,
}

#[derive(Debug, Serialize)]
pub struct Cast {
    pub id: String,
    pub name: String,
    pub full_name: String,
    pub party: String,
    pub state: String,
    pub jurisdiction: String,
    pub choice: String,
}

#[derive(Deserialize)]
struct MemberProfile {
    member_id: String,
    full_name: String,
    jurisdiction: String,
}

fn member_profiles() -> Result<HashMap<String, MemberProfile>, String> {
    let mut profiles = HashMap::new();
    let mut reader =
        csv::Reader::from_reader(include_bytes!("../data/section702-members.csv").as_slice());
    for row in reader.deserialize::<MemberProfile>() {
        let profile = row.map_err(|error| format!("Section 702 roster: {error}"))?;
        if profile.full_name.split_whitespace().count() < 2
            || profile.jurisdiction == "XX"
            || profile.jurisdiction.len() != 2
            || !profile
                .jurisdiction
                .bytes()
                .all(|byte| byte.is_ascii_uppercase())
        {
            return Err(format!("Malformed roster entry for {}", profile.member_id));
        }
        if profiles
            .insert(profile.member_id.clone(), profile)
            .is_some()
        {
            return Err("Duplicate Section 702 roster member".into());
        }
    }
    Ok(profiles)
}

#[derive(Deserialize)]
#[serde(rename_all = "kebab-case")]
struct RollCall {
    vote_metadata: Metadata,
    vote_data: VoteData,
}

#[derive(Deserialize)]
#[serde(rename_all = "kebab-case")]
struct Metadata {
    congress: u16,
    session: String,
    #[serde(alias = "committee")]
    chamber: String,
    rollcall_num: u16,
    legis_num: String,
    vote_question: String,
    amendment_num: Option<u16>,
    amendment_author: Option<String>,
    vote_result: String,
    action_date: String,
    vote_totals: VoteTotals,
}

#[derive(Deserialize)]
#[serde(rename_all = "kebab-case")]
struct VoteTotals {
    totals_by_vote: Tally,
}

#[derive(Deserialize)]
#[serde(rename_all = "kebab-case")]
struct Tally {
    yea_total: usize,
    nay_total: usize,
    present_total: usize,
    not_voting_total: usize,
}

impl Tally {
    fn counts(&self) -> [usize; 4] {
        [
            self.yea_total,
            self.nay_total,
            self.present_total,
            self.not_voting_total,
        ]
    }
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
    #[serde(rename = "@name-id")]
    id: String,
    #[serde(rename = "$text")]
    name: String,
    #[serde(rename = "@party")]
    party: String,
    #[serde(rename = "@state")]
    state: String,
}

struct ExpectedRoll {
    number: u16,
    question: &'static str,
    amendment: Option<(u16, &'static str)>,
    result: &'static str,
    tally: [usize; 4],
}

const AMENDMENT: ExpectedRoll = ExpectedRoll {
    number: 114,
    question: "On Agreeing to the Amendment",
    amendment: Some((1, "Biggs of Arizona Amendment No. 1")),
    result: "Failed",
    tally: [212, 212, 0, 13],
};

const PASSAGE: ExpectedRoll = ExpectedRoll {
    number: 119,
    question: "On Passage",
    amendment: None,
    result: "Passed",
    tally: [273, 147, 0, 11],
};

const AMENDMENT_XML: &str = include_str!("../data/roll114.xml");
const PASSAGE_XML: &str = include_str!("../data/roll119.xml");

pub fn load() -> Result<Vec<Vote>, String> {
    Ok(vec![
        parse(AMENDMENT_XML, &AMENDMENT)?,
        parse(PASSAGE_XML, &PASSAGE)?,
    ])
}

fn parse(xml: &str, expected: &ExpectedRoll) -> Result<Vote, String> {
    let roll = expected.number;
    let record: RollCall =
        quick_xml::de::from_str(xml).map_err(|error| format!("Roll {roll}: {error}"))?;
    let metadata = record.vote_metadata;

    if metadata.congress != 118
        || metadata.session != "2nd"
        || metadata.chamber != "U.S. House of Representatives"
        || metadata.rollcall_num != roll
        || metadata.legis_num != BILL
        || metadata.action_date != VOTE_DATE
    {
        return Err(format!("Roll {roll}: unexpected roll-call metadata"));
    }

    let amendment = metadata
        .amendment_num
        .zip(metadata.amendment_author.as_deref());
    if metadata.vote_question != expected.question
        || metadata.amendment_num.is_some() != metadata.amendment_author.is_some()
        || amendment != expected.amendment
        || metadata.vote_result != expected.result
    {
        return Err(format!(
            "Roll {roll}: unexpected vote question, amendment, or result"
        ));
    }

    let mut ids = HashSet::new();
    let profiles = member_profiles()?;
    let mut counts = [0; 4];
    let mut casts = Vec::with_capacity(record.vote_data.recorded_votes.len());
    for entry in record.vote_data.recorded_votes {
        let Legislator {
            id,
            name,
            party,
            state,
        } = entry.legislator;
        if id.trim().is_empty() || !ids.insert(id.clone()) {
            return Err(format!(
                "Roll {roll}: missing or duplicate legislator ID {id:?}"
            ));
        }
        let profile = profiles
            .get(&id)
            .ok_or_else(|| format!("Roll {roll}: no roster entry for {id}"))?;
        if state != "XX" && state != profile.jurisdiction {
            return Err(format!("Roll {roll}: jurisdiction mismatch for {id}"));
        }
        let choice = entry.vote;
        let index = match choice.as_str() {
            "Aye" => 0,
            "No" => 1,
            "Present" => 2,
            "Not Voting" => 3,
            _ => return Err(format!("Roll {roll}: unexpected recorded vote {choice:?}")),
        };
        counts[index] += 1;
        casts.push(Cast {
            id,
            name,
            full_name: profile.full_name.clone(),
            party,
            state,
            jurisdiction: profile.jurisdiction.clone(),
            choice,
        });
    }
    if counts != metadata.vote_totals.totals_by_vote.counts() || counts != expected.tally {
        return Err(format!(
            "Roll {roll}: recorded votes and expected totals disagree"
        ));
    }

    Ok(Vote {
        roll,
        question: metadata.vote_question,
        result: metadata.vote_result,
        casts,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loads_both_official_roll_calls() {
        let votes = load().unwrap();
        assert_eq!(votes[0].roll, 114);
        assert_eq!(votes[0].casts.len(), 437);
        assert_eq!(votes[1].roll, 119);
        assert_eq!(votes[1].casts.len(), 431);
        let profiles = member_profiles().unwrap();
        assert_eq!(profiles.len(), votes[0].casts.len());
        let norton = votes[0]
            .casts
            .iter()
            .find(|cast| cast.id == "N000147")
            .unwrap();
        assert_eq!(norton.full_name, "Eleanor Holmes Norton");
        assert_eq!(norton.name, "Norton");
        assert_eq!(norton.jurisdiction, "DC");
        assert_eq!(norton.state, "XX");
        assert_eq!(norton.choice, "Aye");
        assert!(votes[1].casts.iter().all(|cast| cast.id != norton.id));
    }

    #[test]
    fn matching_title_does_not_override_wrong_bill() {
        let xml = PASSAGE_XML.replace("<legis-num>H R 7888", "<legis-num>H R 1234");
        assert!(parse(&xml, &PASSAGE).is_err());
    }

    #[test]
    fn amendment_number_and_author_must_match() {
        let xml = AMENDMENT_XML.replace("<amendment-num>1", "<amendment-num>2");
        assert!(parse(&xml, &AMENDMENT).is_err());
    }

    #[test]
    fn rejects_duplicate_member_ids() {
        let xml = AMENDMENT_XML.replace(r#"name-id="A000055""#, r#"name-id="A000370""#);

        assert!(parse(&xml, &AMENDMENT).is_err());
    }

    #[test]
    fn verifies_individual_votes_against_tally() {
        let xml = AMENDMENT_XML.replacen("<vote>Aye</vote>", "<vote>No</vote>", 1);
        assert!(parse(&xml, &AMENDMENT).is_err());
    }
}
