use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::Path;

use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};

use super::historical_party;

#[derive(Deserialize, Serialize)]
pub(super) struct Period {
    pub members: Vec<Member>,
    pub rolls: Vec<Roll>,
}

#[derive(Deserialize, Serialize)]
pub(super) struct Member {
    pub icpsr: i32,
    pub bioguide: String,
    pub name: String,
    pub party: String,
    pub state: String,
}

#[derive(Deserialize, Serialize)]
pub(super) struct Roll {
    pub number: i32,
    pub date: String,
    pub bill: String,
    pub question: String,
    pub description: String,
    pub vote_desc: String,
    pub choices: Vec<u8>,
}

#[derive(Deserialize)]
struct MemberRow<'a> {
    congress: i32,
    chamber: &'a str,
    icpsr: i32,
    bioguide_id: String,
    bioname: String,
    party_code: &'a str,
    state_abbrev: String,
}

#[derive(Deserialize)]
struct RollRow<'a> {
    congress: i32,
    chamber: &'a str,
    rollnumber: i32,
    date: String,
    bill_number: String,
    vote_question: String,
    dtl_desc: String,
    vote_desc: String,
}

#[derive(Deserialize)]
struct VoteRow<'a> {
    congress: i32,
    chamber: &'a str,
    rollnumber: i32,
    icpsr: i32,
    cast_code: u8,
}

type Key = (i32, &'static str);

fn period_key(congress: i32, chamber: &str) -> Result<Option<Key>> {
    if !(1..=106).contains(&congress) {
        return Ok(None);
    }

    match chamber {
        "House" => Ok(Some((congress, "house"))),
        "Senate" => Ok(Some((congress, "senate"))),
        "President" | "Vice President" => Ok(None),
        _ => anyhow::bail!("unexpected Voteview chamber {chamber} in Congress {congress}"),
    }
}

#[derive(Default)]
struct ImportPeriod {
    members: Vec<Member>,
    rolls: Vec<Roll>,
    member_indices: HashMap<i32, usize>,
    roll_indices: HashMap<i32, usize>,
}

pub(super) fn read(dir: &Path) -> Result<BTreeMap<(i32, String), Period>> {
    let mut periods = BTreeMap::<Key, ImportPeriod>::new();
    let mut presidents = HashSet::new();
    let mut record = csv::StringRecord::new();

    let mut members = csv::Reader::from_path(dir.join("HSall_members.csv"))?;
    let headers = members.headers()?.clone();
    while members.read_record(&mut record)? {
        let row: MemberRow = record.deserialize(Some(&headers))?;
        let Some(key) = period_key(row.congress, row.chamber)? else {
            if matches!(row.chamber, "President" | "Vice President") {
                presidents.insert((row.congress, row.icpsr));
            }
            continue;
        };
        let period = periods.entry(key).or_default();
        ensure!(
            period
                .member_indices
                .insert(row.icpsr, period.members.len())
                .is_none(),
            "duplicate Voteview member {key:?} ICPSR {}",
            row.icpsr
        );
        let code = row.party_code.strip_suffix(".0").unwrap_or(row.party_code);
        let code = code.parse().with_context(|| {
            format!(
                "invalid Voteview party code {code:?} for {key:?} ICPSR {}",
                row.icpsr
            )
        })?;
        period.members.push(Member {
            icpsr: row.icpsr,
            bioguide: row.bioguide_id,
            name: row.bioname,
            party: historical_party::label(code),
            state: row.state_abbrev,
        });
    }

    let mut rolls = csv::Reader::from_path(dir.join("HSall_rollcalls.csv"))?;
    let headers = rolls.headers()?.clone();
    while rolls.read_record(&mut record)? {
        let row: RollRow = record.deserialize(Some(&headers))?;
        let Some(key) = period_key(row.congress, row.chamber)? else {
            continue;
        };
        let period = periods
            .get_mut(&key)
            .with_context(|| format!("missing Voteview roster for {key:?}"))?;
        ensure!(
            period
                .roll_indices
                .insert(row.rollnumber, period.rolls.len())
                .is_none(),
            "duplicate Voteview roll {key:?} #{}",
            row.rollnumber
        );
        period.rolls.push(Roll {
            number: row.rollnumber,
            date: row.date,
            bill: row.bill_number,
            question: row.vote_question,
            description: row.dtl_desc,
            vote_desc: row.vote_desc,
            choices: vec![u8::MAX; period.members.len()],
        });
    }

    let mut votes = csv::Reader::from_path(dir.join("HSall_votes.csv"))?;
    let headers = votes.headers()?.clone();
    let congress_column = headers
        .iter()
        .position(|field| field == "congress")
        .context("missing Voteview congress column")?;
    while votes.read_record(&mut record)? {
        let congress = record[congress_column]
            .parse::<i32>()
            .context("invalid Voteview vote congress")?;
        if !(1..=106).contains(&congress) {
            continue;
        }
        let row: VoteRow = record.deserialize(Some(&headers))?;
        let Some(key) = period_key(row.congress, row.chamber)? else {
            continue;
        };
        let period = periods
            .get_mut(&key)
            .with_context(|| format!("missing Voteview roster for {key:?}"))?;
        let roll_index = *period
            .roll_indices
            .get(&row.rollnumber)
            .with_context(|| format!("missing Voteview roll {key:?} #{}", row.rollnumber))?;
        let Some(&member_index) = period.member_indices.get(&row.icpsr) else {
            ensure!(
                presidents.contains(&(row.congress, row.icpsr)),
                "missing Voteview member {key:?} ICPSR {} on roll {}",
                row.icpsr,
                row.rollnumber
            );
            continue;
        };
        let choice = &mut period.rolls[roll_index].choices[member_index];
        ensure!(
            row.cast_code <= 9 && *choice == u8::MAX,
            "invalid or repeated Voteview cast {key:?} roll {} ICPSR {} cast code {}",
            row.rollnumber,
            row.icpsr,
            row.cast_code
        );
        *choice = row.cast_code;
    }

    Ok(periods
        .into_iter()
        .map(|((congress, chamber), mut period)| {
            for roll in &mut period.rolls {
                for choice in &mut roll.choices {
                    if *choice == u8::MAX {
                        *choice = 0;
                    }
                }
            }
            (
                (congress, chamber.to_owned()),
                Period {
                    members: period.members,
                    rolls: period.rolls,
                },
            )
        })
        .collect())
}
