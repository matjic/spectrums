use super::{bulk_house, store};
use anyhow::{Context, Result, ensure};
use sqlx::PgPool;
use std::{
    collections::{HashMap, HashSet},
    path::Path,
};

pub async fn import(pool: &PgPool, chamber: &str, congress: i32, dir: &Path) -> Result<()> {
    let read = |table: &str| {
        let path = dir.join(format!("{table}-{congress}.csv"));
        std::fs::read(&path).with_context(|| format!("read {}", path.display()))
    };
    let metadata = read("roll_call_votes")?;
    let members = read("member_votes")?;
    ingest(pool, chamber, congress, metadata, members).await
}

// Final session counts from the Clerk's pagination totals and Senate LIS menus.
// These closed sessions have consecutive numbers, including vacated rolls.
fn expected(chamber: &str, year: i32) -> Result<i32> {
    let counts = match chamber {
        "house" => [
            512, 484, 677, 544, 671, 543, 1186, 690, 991, 664, 949, 659, 641, 564, 705, 622, 710,
            500, 701, 253, 449, 549,
        ],
        "senate" => [
            380, 253, 459, 216, 366, 279, 442, 215, 397, 299, 235, 251, 291, 366, 339, 163, 325,
            274, 428, 292, 528, 421,
        ],
        _ => anyhow::bail!("invalid chamber"),
    };
    ensure!((2001..=2022).contains(&year), "invalid historical session");
    Ok(counts[(year - 2001) as usize])
}

pub(super) fn verify_numbers(chamber: &str, year: i32, numbers: &[i32]) -> Result<()> {
    ensure!(
        numbers.iter().copied().eq(1..=expected(chamber, year)?),
        "incomplete {chamber} {year} historical index"
    );
    Ok(())
}

fn url(table: &str, chamber: &str, congress: i32) -> String {
    let sort = if table == "member_votes" {
        "&_sort=rowid"
    } else {
        ""
    };
    format!(
        "https://regs.datadawn.org/openregs/{table}.csv?congress={congress}&chamber={chamber}&_stream=on&_nofacet=1&_size=max{sort}"
    )
}

pub(super) async fn download(pool: &PgPool, chamber: &str, congress: i32) -> Result<()> {
    let client = reqwest::Client::builder()
        .https_only(true)
        .timeout(std::time::Duration::from_secs(300))
        .user_agent("spectrums/0.1")
        .build()?;
    let metadata = super::fetch::get(&client, &url("roll_call_votes", chamber, congress)).await?;
    let members = super::fetch::get(&client, &url("member_votes", chamber, congress)).await?;
    ingest(pool, chamber, congress, metadata, members).await
}

async fn ingest(
    pool: &PgPool,
    chamber: &str,
    congress: i32,
    metadata: Vec<u8>,
    members: Vec<u8>,
) -> Result<()> {
    let rolls = match chamber {
        "house" => bulk_house::parse(congress, &metadata, &members)?,
        "senate" => bulk_house::parse_senate(congress, &metadata, &members)?,
        _ => anyhow::bail!("invalid chamber"),
    };
    ensure!(!rolls.is_empty(), "no valid rolls in bulk file");
    let ids: Vec<(String, Option<String>)> = sqlx::query_as("SELECT bioguide,lis FROM members")
        .fetch_all(pool)
        .await?;
    let roster: HashMap<_, _> = ids.into_iter().collect();
    ensure!(
        !roster.is_empty(),
        "load member roster before importing votes"
    );
    let existing: Vec<(i32, i32)> =
        sqlx::query_as("SELECT session,number FROM rolls WHERE chamber=$1 AND congress=$2")
            .bind(chamber)
            .bind(congress)
            .fetch_all(pool)
            .await?;
    let existing: HashSet<_> = existing.into_iter().collect();
    let mut expected_keys = HashSet::new();
    #[derive(serde::Deserialize)]
    struct Key {
        session: i32,
        roll_call_number: i32,
    }
    for row in csv::Reader::from_reader(&metadata[..]).deserialize::<Key>() {
        let key = row?;
        ensure!(
            expected_keys.insert((key.session, key.roll_call_number)),
            "duplicate index entry"
        );
    }
    let expected = expected_keys.len();
    let mut tx = pool.begin().await?;
    let mut versions = Vec::new();
    for (table, bytes) in [("roll_call_votes", &metadata), ("member_votes", &members)] {
        let key = format!("datadawn-{table}-{chamber}-{congress}");
        let url = url(table, chamber, congress);
        store::capture(&mut tx, &key, &url, bytes).await?;
        let id: i64 = sqlx::query_scalar("SELECT version_id FROM sources WHERE source_key=$1")
            .bind(key)
            .fetch_one(&mut *tx)
            .await?;
        versions.push(id);
    }
    for session in [1, 2] {
        let mut numbers: Vec<_> = expected_keys
            .iter()
            .filter_map(|(s, n)| (*s == session).then_some(*n))
            .collect();
        numbers.sort_unstable();
        ensure!(!numbers.is_empty() && numbers[0] > 0, "invalid bulk index");
        let year = 1787 + congress * 2 + session - 1;
        verify_numbers(chamber, year, &numbers)?;
        let result=sqlx::query("INSERT INTO bulk_indexes(chamber,year,numbers,metadata_version) VALUES ($1,$2,$3,$4)
            ON CONFLICT(chamber,year) DO UPDATE SET numbers=excluded.numbers,metadata_version=excluded.metadata_version
            WHERE bulk_indexes.numbers <@ excluded.numbers")
            .bind(chamber).bind(year).bind(&numbers).bind(versions[0]).execute(&mut *tx).await?;
        ensure!(
            result.rows_affected() == 1,
            "bulk index lost previously listed rolls"
        );
    }
    tx.commit().await?;
    let mut added = 0;
    let mut unresolved = 0;
    'rolls: for mut r in rolls {
        ensure!(
            r.chamber == chamber
                && r.congress == congress
                && matches!(r.session, 1 | 2)
                && r.number > 0,
            "unexpected bulk identity"
        );
        if existing.contains(&(r.session, r.number)) {
            continue;
        }
        for c in &mut r.casts {
            if chamber == "senate" {
                let Some(Some(lis)) = roster.get(&c.source_id) else {
                    eprintln!(
                        "Skipped {chamber} {congress}/{}/{}: no LIS for {}",
                        r.session, r.number, c.source_id
                    );
                    unresolved += 1;
                    continue 'rolls;
                };
                c.source_id.clone_from(lis);
            }
        }
        let url = format!(
            "https://regs.datadawn.org/openregs/member_votes?congress={congress}&chamber={chamber}&session={}&roll_call_number={}",
            r.session, r.number
        );
        let snapshot = serde_json::to_vec(&(versions.as_slice(), &r))?;
        if store::roll(pool, &r, &url, &snapshot).await? {
            added += 1;
        }
    }
    let stored: Vec<(i32, i32)> =
        sqlx::query_as("SELECT session,number FROM rolls WHERE chamber=$1 AND congress=$2")
            .bind(chamber)
            .bind(congress)
            .fetch_all(pool)
            .await?;
    for key in stored {
        expected_keys.remove(&key);
    }
    if !expected_keys.is_empty() {
        eprintln!("Missing roll numbers by session: {expected_keys:?}");
    }

    println!("{chamber} {congress}: {added} newly imported from {expected} listed rolls");
    ensure!(
        unresolved == 0 && expected_keys.is_empty(),
        "incomplete bulk import, run sync-votes to resolve gaps"
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_historical_session_boundaries_and_interior_numbers() {
        let mut rolls: Vec<_> = (1..=1186).collect();
        verify_numbers("house", 2007, &rolls).unwrap();
        rolls[99] = 99;
        assert!(verify_numbers("house", 2007, &rolls).is_err());
        assert!(verify_numbers("senate", 2001, &(1..=379).collect::<Vec<_>>()).is_err());
        assert!(expected("house", 2023).is_err());
        assert_eq!(
            (2001..=2022)
                .map(|y| expected("house", y).unwrap())
                .sum::<i32>(),
            14264
        );
        assert_eq!(
            (2001..=2022)
                .map(|y| expected("senate", y).unwrap())
                .sum::<i32>(),
            7219
        );
    }
}
