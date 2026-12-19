//! Run with cargo run --release --example voteview_overlap -- /path/to/voteview
//! Set DATABASE_URL to the local Spectrums PostgreSQL connection string.
//! Only roll matches checked by official roll number, session, and date enter cast overlap.
//! The strict denominator includes Yes, No, Present, and Not Voting. The directional
//! denominator includes rows where both sources record Yes or No.

use anyhow::{Context, Result, ensure};
use chrono::NaiveDate;
use serde::Deserialize;
use sqlx::postgres::PgPoolOptions;
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    path::PathBuf,
};

const FIRST: i32 = 107;
const LAST: i32 = 119;
type Key = (i32, u8, i32);
type OfficialKey = (i32, u8, i32, i32);

#[derive(Deserialize)]
struct Roll {
    congress: i32,
    chamber: String,
    rollnumber: i32,
    date: NaiveDate,
    session: String,
    clerk_rollnumber: String,
}

#[derive(Deserialize)]
struct Member {
    congress: i32,
    chamber: String,
    icpsr: i32,
    bioguide_id: Option<String>,
}

#[derive(Deserialize)]
struct Vote {
    congress: i32,
    chamber: String,
    rollnumber: i32,
    icpsr: String,
    cast_code: u8,
}

#[derive(Default)]
struct Stats {
    voteview_rolls: usize,
    official_rolls: usize,
    matched_rolls: usize,
    unkeyed_rolls: usize,
    date_mismatch: usize,
    duplicate_roll_key: usize,
    voteview_casts: usize,
    official_casts: usize,
    duplicate_cast: usize,
    unmapped: usize,
    missing_cast: usize,
    unmatched_official: usize,
    named_choices: usize,
    ambiguous_codes: usize,
    strict_equal: usize,
    strict_diff: usize,
    directional_equal: usize,
    directional_diff: usize,
}

fn chamber(value: &str) -> Option<u8> {
    match value {
        "House" | "house" => Some(0),
        "Senate" | "senate" => Some(1),
        _ => None,
    }
}

fn bioguide(value: &str) -> Option<u32> {
    let (letter, digits) = value.split_at_checked(1)?;
    if value.len() != 7
        || !letter.as_bytes()[0].is_ascii_uppercase()
        || !digits.bytes().all(|digit| digit.is_ascii_digit())
    {
        return None;
    }
    Some(u32::from(letter.as_bytes()[0]) * 1_000_000 + digits.parse::<u32>().ok()?)
}

fn official_choice(value: &str) -> u8 {
    match value {
        "Yea" | "Aye" => 1,
        "Nay" | "No" => 6,
        "Present" | "Present, Giving Live Pair" => 7,
        "Not Voting" => 9,
        _ => 0, // The source may use a candidate name or impeachment verdict.
    }
}

#[tokio::main]
async fn main() -> Result<()> {
    let directory = std::env::args_os()
        .nth(1)
        .map(PathBuf::from)
        .context("provide the directory containing the three Voteview CSV files")?;
    let url = std::env::var("DATABASE_URL").context("set DATABASE_URL")?;
    let pool = PgPoolOptions::new()
        .max_connections(1)
        .connect(&url)
        .await?;
    let mut transaction = pool.begin().await?;
    sqlx::query("SET TRANSACTION ISOLATION LEVEL REPEATABLE READ READ ONLY")
        .execute(&mut *transaction)
        .await?;

    let mut totals = BTreeMap::<(i32, u8), Stats>::new();
    let official_rolls = sqlx::query_as::<_, (i64, i32, String, i32, i32, String)>(
        "SELECT version_id,congress,chamber,session,number,action_date::text FROM rolls
         WHERE congress BETWEEN $1 AND $2",
    )
    .bind(FIRST)
    .bind(LAST)
    .fetch_all(&mut *transaction)
    .await?;
    let mut official = HashMap::<OfficialKey, (i64, NaiveDate)>::new();
    for (id, congress, area, session, number, date) in official_rolls {
        let area = chamber(&area).context("unknown official chamber")?;
        totals.entry((congress, area)).or_default().official_rolls += 1;
        ensure!(
            official
                .insert((congress, area, session, number), (id, date.parse()?))
                .is_none(),
            "duplicate official roll key"
        );
    }

    let mut match_candidates = Vec::<(Key, i64)>::new();
    let mut use_count = HashMap::<i64, usize>::new();
    let mut reader = csv::Reader::from_path(directory.join("HSall_rollcalls.csv"))?;
    for row in reader.deserialize::<Roll>() {
        let roll = row?;
        let Some(area) = chamber(&roll.chamber) else {
            continue;
        };
        if !(FIRST..=LAST).contains(&roll.congress) {
            continue;
        }
        let stats = totals.entry((roll.congress, area)).or_default();
        stats.voteview_rolls += 1;
        let (Ok(session), Ok(number)) = (
            roll.session.trim_end_matches(".0").parse::<i32>(),
            roll.clerk_rollnumber.trim_end_matches(".0").parse::<i32>(),
        ) else {
            stats.unkeyed_rolls += 1;
            continue;
        };
        if let Some(&(id, date)) = official.get(&(roll.congress, area, session, number)) {
            if roll.date == date {
                match_candidates.push(((roll.congress, area, roll.rollnumber), id));
                *use_count.entry(id).or_default() += 1;
            } else {
                stats.date_mismatch += 1;
            }
        }
    }

    let mut roll_ids = HashMap::new();
    for (key, id) in match_candidates {
        let stats = totals.entry((key.0, key.1)).or_default();
        if use_count[&id] > 1 {
            stats.duplicate_roll_key += 1;
            continue;
        }
        ensure!(
            roll_ids.insert(key, id).is_none(),
            "duplicate Voteview roll number {key:?}"
        );
        stats.matched_rolls += 1;
    }
    ensure!(
        !roll_ids.is_empty(),
        "no rolls matched the official database"
    );

    let mut identities = HashMap::<Key, Option<u32>>::new();
    let mut reader = csv::Reader::from_path(directory.join("HSall_members.csv"))?;
    for row in reader.deserialize::<Member>() {
        let member = row?;
        let Some(area) = chamber(&member.chamber) else {
            continue;
        };
        if !(FIRST..=LAST).contains(&member.congress) {
            continue;
        }
        let key = (member.congress, area, member.icpsr);
        if let Some(id) = member.bioguide_id.as_deref().and_then(bioguide) {
            identities
                .entry(key)
                .and_modify(|old| {
                    if *old != Some(id) {
                        *old = None;
                    }
                })
                .or_insert(Some(id));
        }
    }

    let mut casts = HashMap::<(i64, u32), u8>::new();
    let lis_to_bioguide: HashMap<_, _> = sqlx::query_as::<_, (String, String)>(
        "SELECT lis,bioguide FROM members WHERE lis IS NOT NULL",
    )
    .fetch_all(&mut *transaction)
    .await?
    .into_iter()
    .collect();
    for congress in FIRST..=LAST {
        let rows = sqlx::query_as::<_, (i64, String, String, String)>(
            "SELECT version_id,chamber,source_id,choice FROM cast_records JOIN roll_records USING(version_id)
             WHERE congress=$1 AND version_id=ANY($2)"
        ).bind(congress)
            .bind(roll_ids.iter().filter(|(key, _)| key.0 == congress).map(|(_, &id)| id).collect::<Vec<_>>())
            .fetch_all(&mut *transaction).await?;
        for (id, area, source_id, choice) in rows {
            let area = chamber(&area).context("unknown official cast chamber")?;
            let stats = totals.get_mut(&(congress, area)).unwrap();
            stats.official_casts += 1;
            let member = if area == 0 {
                Some(source_id.as_str())
            } else {
                lis_to_bioguide.get(&source_id).map(String::as_str)
            };
            if let Some(member) = member.and_then(bioguide) {
                ensure!(
                    casts
                        .insert((id, member), official_choice(&choice))
                        .is_none(),
                    "duplicate official cast {id}/{member}"
                );
            }
        }
    }
    transaction.commit().await?;

    eprintln!(
        "Loaded {} matched official casts, scanning Voteview",
        casts.len()
    );
    let mut seen = HashSet::new();
    let mut conflicts = BTreeMap::<(u8, u8, u8), usize>::new();
    let mut reader = csv::Reader::from_path(directory.join("HSall_votes.csv"))?;
    let headers = reader.headers()?.clone();
    let congress_column = headers
        .iter()
        .position(|name| name == "congress")
        .context("votes CSV missing congress column")?;
    let mut row = csv::StringRecord::new();
    while reader.read_record(&mut row)? {
        let congress: i32 = row[congress_column].parse()?;
        if !(FIRST..=LAST).contains(&congress) {
            continue;
        }
        let vote: Vote = row.deserialize(Some(&headers))?;
        let Some(area) = chamber(&vote.chamber) else {
            continue;
        };
        let Some(&id) = roll_ids.get(&(vote.congress, area, vote.rollnumber)) else {
            continue;
        };
        if vote.cast_code == 0 {
            continue;
        } // Voteview: member was outside the roll's eligibility.
        let stats = totals.get_mut(&(vote.congress, area)).unwrap();
        stats.voteview_casts += 1;
        let icpsr = vote.icpsr.trim_end_matches(".0").parse()?;
        let Some(Some(&member)) = identities
            .get(&(vote.congress, area, icpsr))
            .map(Option::as_ref)
        else {
            stats.unmapped += 1;
            continue;
        };
        if !seen.insert((id, member)) {
            stats.duplicate_cast += 1;
            continue;
        }
        let Some(choice) = casts.remove(&(id, member)) else {
            stats.missing_cast += 1;
            continue;
        };
        if choice == 0 {
            stats.named_choices += 1;
            continue;
        }
        let code = match vote.cast_code {
            1 | 6 | 9 => vote.cast_code,
            7 | 8 => 7,
            2..=5 => {
                stats.ambiguous_codes += 1;
                continue; // Paired and announced positions are not equivalent to recorded casts.
            }
            _ => anyhow::bail!("unknown Voteview cast code {}", vote.cast_code),
        };
        if code == choice {
            stats.strict_equal += 1;
        } else {
            stats.strict_diff += 1;
            *conflicts.entry((area, code, choice)).or_default() += 1;
        }
        if matches!(code, 1 | 6) && matches!(choice, 1 | 6) {
            if code == choice {
                stats.directional_equal += 1;
            } else {
                stats.directional_diff += 1;
            }
        }
    }

    println!(
        "congress\tchamber\tvv_rolls\tpg_rolls\tmatched_rolls\tunkeyed\tdate_mismatch\tduplicate_roll_key\tvv_casts\tpg_casts\tduplicate_cast\tunmapped\tmissing_pg_cast\tpg_without_vv_cast\tnamed\tpaired_or_announced\tstrict_equal\tstrict_diff\tdirectional_equal\tdirectional_diff"
    );
    for ((congress, area), s) in &mut totals {
        // Exclusions partition Voteview casts, including duplicates and unmatched identities.
        let matched = s.strict_equal + s.strict_diff + s.ambiguous_codes + s.named_choices;
        s.unmatched_official = s.official_casts - matched;
        println!(
            "{}",
            [
                congress.to_string(),
                ["House", "Senate"][usize::from(*area)].into(),
                s.voteview_rolls.to_string(),
                s.official_rolls.to_string(),
                s.matched_rolls.to_string(),
                s.unkeyed_rolls.to_string(),
                s.date_mismatch.to_string(),
                s.duplicate_roll_key.to_string(),
                s.voteview_casts.to_string(),
                s.official_casts.to_string(),
                s.duplicate_cast.to_string(),
                s.unmapped.to_string(),
                s.missing_cast.to_string(),
                s.unmatched_official.to_string(),
                s.named_choices.to_string(),
                s.ambiguous_codes.to_string(),
                s.strict_equal.to_string(),
                s.strict_diff.to_string(),
                s.directional_equal.to_string(),
                s.directional_diff.to_string(),
            ]
            .join("\t")
        );
    }
    eprintln!("Conflict buckets (chamber index, Voteview code, official code): {conflicts:?}");
    Ok(())
}
