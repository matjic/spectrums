// Secondary Senate data for modern sessions. Historical bulk loads use bulk.rs.
use super::{Roll, bulk_house, fetch, store};
use anyhow::{Context, Result, ensure};
use serde::Deserialize;
use sqlx::PgPool;
use std::collections::HashMap;

const BASE: &str = "https://regs.datadawn.org/openregs";

pub(super) fn denied(error: &anyhow::Error, year: i32) -> bool {
    year >= 2023
        && error
            .downcast_ref::<reqwest::Error>()
            .and_then(reqwest::Error::status)
            == Some(reqwest::StatusCode::FORBIDDEN)
}

fn session(year: i32) -> (i32, i32) {
    ((year - 1789) / 2 + 1, 2 - year % 2)
}

fn filter(year: i32) -> String {
    let (congress, session) = session(year);
    format!("congress={congress}&chamber=senate&session={session}")
}

#[derive(Deserialize)]
struct Index {
    rows: Vec<Entry>,
    filtered_table_rows_count: usize,
    truncated: bool,
    next: serde_json::Value,
}

#[derive(Deserialize)]
struct Entry {
    congress: i32,
    chamber: String,
    session: i32,
    roll_call_number: i32,
}

fn parse_index(year: i32, bytes: &[u8]) -> Result<Vec<i32>> {
    let index: Index = serde_json::from_slice(bytes)?;
    ensure!(
        !index.truncated
            && index.next.is_null()
            && !index.rows.is_empty()
            && index.filtered_table_rows_count == index.rows.len(),
        "Incomplete DataDawn index"
    );
    let mut numbers = Vec::new();
    for row in index.rows {
        ensure!(
            row.chamber == "senate" && (row.congress, row.session) == session(year),
            "Wrong DataDawn session"
        );
        numbers.push(row.roll_call_number);
    }
    numbers.sort_unstable();
    ensure!(
        numbers.iter().copied().eq(1..=numbers.len() as i32),
        "Duplicate or missing DataDawn roll"
    );
    Ok(numbers)
}

pub(super) async fn numbers(client: &reqwest::Client, year: i32) -> Result<Vec<i32>> {
    let url = format!(
        "{BASE}/roll_call_votes.json?{}&_size=max&_shape=objects&_col=date",
        filter(year)
    );
    parse_index(year, &fetch::get(client, &url).await?)
}

fn parse_roll(year: i32, number: i32, metadata: &[u8], members: &[u8]) -> Result<Roll> {
    let (congress, session) = session(year);
    let mut rolls = bulk_house::parse_senate(congress, metadata, members)?;
    ensure!(rolls.len() == 1, "Expected one validated DataDawn roll");
    let roll = rolls.pop().unwrap();
    ensure!(
        roll.session == session && roll.number == number,
        "Wrong DataDawn roll"
    );
    ensure!(
        (1..=100).contains(&roll.casts.len()),
        "Invalid Senate cast count"
    );
    Ok(roll)
}

pub(super) async fn download(
    pool: &PgPool,
    client: &reqwest::Client,
    year: i32,
    number: i32,
) -> Result<()> {
    let query = format!("{}&roll_call_number={number}", filter(year));
    let get = |table: &str| format!("{BASE}/{table}.csv?{query}&_size=max");
    let metadata = fetch::get(client, &get("roll_call_votes")).await?;
    let members = fetch::get(client, &get("member_votes")).await?;
    let mut roll = parse_roll(year, number, &metadata, &members)?;
    let ids: Vec<(String, String)> =
        sqlx::query_as("SELECT bioguide,lis FROM members WHERE lis IS NOT NULL")
            .fetch_all(pool)
            .await?;
    let roster: HashMap<_, _> = ids.into_iter().collect();
    for cast in &mut roll.casts {
        cast.source_id = roster
            .get(&cast.source_id)
            .with_context(|| format!("Missing Senate LIS ID for {}", cast.source_id))?
            .clone();
    }
    let locator = format!("{BASE}/member_votes?{query}");
    // Both raw CSV documents are needed to reconstruct the roll and verify the tally.
    let snapshot = serde_json::to_vec(&serde_json::json!({
        "roll_call_votes": std::str::from_utf8(&metadata)?,
        "member_votes": std::str::from_utf8(&members)?,
    }))?;
    store::roll(pool, &roll, &locator, &snapshot).await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn only_modern_forbidden_responses_enable_fallback() {
        for (status, expected) in [(403, true), (404, false), (503, false)] {
            let response = axum::http::Response::builder()
                .status(status)
                .body(Vec::<u8>::new())
                .unwrap();
            let error = reqwest::Response::from(response)
                .error_for_status()
                .unwrap_err();
            let error = anyhow::Error::new(error).context("fetch Senate roll index");
            assert_eq!(denied(&error, 2026), expected);
            assert!(!denied(&error, 2022));
        }
        assert!(!denied(&anyhow::anyhow!("invalid XML"), 2026));
    }

    #[test]
    fn index_must_cover_one_complete_session() {
        let row = json!({"congress":119, "session":2, "chamber":"senate", "roll_call_number":1});
        let index =
            json!({"rows":[row], "next":null, "truncated":false, "filtered_table_rows_count":1});
        let parse = |value: &serde_json::Value| parse_index(2026, value.to_string().as_bytes());
        assert_eq!(parse(&index).unwrap(), [1]);
        for (key, value) in [
            ("next", json!("cursor")),
            ("truncated", json!(true)),
            ("filtered_table_rows_count", json!(2)),
        ] {
            let mut bad = index.clone();
            bad[key] = value;
            assert!(parse(&bad).is_err());
        }
        for (key, value) in [
            ("session", json!(1)),
            ("chamber", json!("house")),
            ("roll_call_number", json!(2)),
        ] {
            let mut bad = index.clone();
            bad["rows"][0][key] = value;
            assert!(parse(&bad).is_err());
        }
    }

    #[test]
    fn roll_requires_correct_identity_and_complete_tally() {
        let meta = include_bytes!("../../tests/fixtures/datadawn-roll-340.csv");
        let votes = include_str!("../../tests/fixtures/datadawn-votes-340.csv");
        let roll = parse_roll(2026, 340, meta, votes.as_bytes()).unwrap();
        assert_eq!(roll.casts.len(), 100);
        assert_eq!(roll.measure.as_deref(), Some("S. 4784"));
        assert_eq!(roll.casts.iter().filter(|c| c.choice == "Yea").count(), 56);
        assert!(parse_roll(2026, 339, meta, votes.as_bytes()).is_err());
        assert!(parse_roll(2025, 340, meta, votes.as_bytes()).is_err());
        assert!(
            parse_roll(
                2026,
                340,
                meta,
                votes.replacen(",Nay", ",Yea", 1).as_bytes()
            )
            .is_err()
        );
        assert!(
            parse_roll(
                2026,
                340,
                meta,
                votes.trim_end().rsplit_once('\n').unwrap().0.as_bytes()
            )
            .is_err()
        );
    }
}
