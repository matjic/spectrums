mod bill_ids;
mod billparse;
mod bills;
mod bulk;
mod bulk_house;
#[cfg(test)]
mod db_tests;
mod fetch;
mod floor;
mod house;
mod house_index;
mod legacy;
mod members;
mod office;
mod senate;
mod senate_index;
mod statements;
mod store;
mod sync;

#[derive(Debug, serde::Serialize)]
pub struct Roll {
    pub chamber: String, // house or senate
    pub congress: i32,
    pub session: i32,
    pub number: i32,
    pub date: String, // YYYY-MM-DD
    pub question: String,
    pub result: String,
    pub measure: Option<String>,
    pub amendment: Option<String>,
    pub description: Option<String>,
    pub casts: Vec<Cast>,
}

#[derive(Debug, serde::Serialize)]
pub struct Cast {
    pub source_id: String, // bioguide (house), lis (senate)
    pub name: String,
    pub party: String,
    pub state: String,
    pub choice: String,
}

#[derive(Debug, serde::Serialize)]
pub struct Member {
    pub bioguide: String,
    pub lis: Option<String>,
    pub name: String,
    pub terms: Vec<Term>,
}

#[derive(Debug, serde::Serialize)]
pub struct Term {
    pub chamber: String,
    pub start_date: String,
    pub end_date: String,
    pub state: String,
    pub district: Option<i32>,
    pub party: String,
}

mod cli;
mod committees;
mod current_committees;
mod datadawn;
mod directory;
mod directory_match;
mod historical_committees;
mod leadership;
use anyhow::{Context, Result};
use chrono::{DateTime, Datelike, Timelike, Utc};
use cli::Command;
use sqlx::postgres::PgPoolOptions;

pub(crate) const LAST_CONGRESS: i32 = 120;
pub(crate) const LAST_SESSION_YEAR: i32 = 1788 + 2 * LAST_CONGRESS;

// Keep the same boundary as the coverage workflow. Noon Eastern on January 3
// of odd years is 17:00 UTC. Until then the outgoing Congress can still vote.
pub(crate) fn current_session_year(now: DateTime<Utc>) -> i32 {
    let year = now.year();
    if year % 2 == 1 && (now.ordinal(), now.hour()) < (3, 17) {
        year - 1
    } else {
        year
    }
}

fn sync_end_year() -> Result<i32> {
    let elapsed = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH)?;
    let now = DateTime::from_timestamp(elapsed.as_secs().try_into()?, 0)
        .context("invalid system clock")?;
    Ok(current_session_year(now).min(LAST_SESSION_YEAR))
}

pub async fn run(args: &[String]) -> Result<()> {
    let command = cli::parse(args)?;
    let url = std::env::var("DATABASE_URL").context("set DATABASE_URL for ingestion")?;
    let pool = PgPoolOptions::new()
        .max_connections(2)
        .connect(&url)
        .await?;
    match command {
        Command::Migrate => {
            sqlx::migrate!().run(&pool).await?;
            println!("Database migrations applied");
        }
        Command::Bulk(name, congress, path) => {
            bulk::import(&pool, &name, congress, std::path::Path::new(&path)).await?
        }
        Command::Status => store::status(&pool).await?,
        Command::Sync(name) => sync::run(&pool, name.as_deref(), 2001..=sync_end_year()?).await?,
        Command::SyncYears(name, first, last) => {
            sync::run(&pool, Some(&name), first..=last).await?
        }
        Command::SyncBills(year) => {
            println!("linked-rolls|{}", bills::sync_session(&pool, year).await?);
        }
        Command::FillGaps(limit) => fill_gaps(&pool, limit).await?,
        Command::Automate => crate::review::automate(&pool, None).await?,
        Command::Statements => statements::publish(&pool).await?,
        Command::Floor { date, page } => statements::collect(&pool, &date, &page).await?,
        Command::Ideas => crate::ideas::rebuild(&pool).await?,
        Command::Leadership => leadership::run(&pool).await?,
        Command::Committees => committees::run(&pool).await?,
        Command::Bills(dir) => {
            bills::run(&pool, dir.as_deref()).await?;
            crate::ideas::rebuild(&pool).await?;
        }
        Command::Members => {
            let client = fetch::client()?;
            let mut rosters = Vec::new();
            for key in ["current", "historical"] {
                let url = fetch::member_url(key);
                let bytes = fetch::get(&client, &url)
                    .await
                    .with_context(|| format!("fetch {url}"))?;
                let people = members::parse(&bytes).with_context(|| format!("parse {url}"))?;
                rosters.push(store::Roster {
                    key,
                    url,
                    bytes,
                    people,
                });
            }
            store::members(&pool, &rosters).await?;
            leadership::run(&pool).await?;
            store::status(&pool).await?;
        }
        Command::Rolls {
            chamber,
            year,
            first,
            last,
        } => {
            let client = fetch::client()?;
            for number in first..=last {
                let url = fetch::roll_url(&chamber, year, number);
                let bytes = fetch::get(&client, &url)
                    .await
                    .with_context(|| format!("fetch {url}"))?;
                save(&pool, &chamber, year, number, &url, &bytes)
                    .await
                    .with_context(|| format!("import {url}"))?;
                if number < last {
                    tokio::time::sleep(std::time::Duration::from_millis(300)).await;
                }
            }
        }
        Command::Import {
            chamber,
            year,
            number,
            path,
        } => {
            let file = std::fs::canonicalize(&path)?;
            let locator = reqwest::Url::from_file_path(&file)
                .map_err(|_| anyhow::anyhow!("invalid file path"))?;
            let bytes = std::fs::read(file)?;
            save(&pool, &chamber, year, number, locator.as_str(), &bytes).await?;
        }
    }
    pool.close().await;
    Ok(())
}

async fn save(
    pool: &sqlx::PgPool,
    chamber: &str,
    year: i32,
    number: i32,
    locator: &str,
    bytes: &[u8],
) -> Result<()> {
    let roll = match chamber {
        "house" => house::parse(bytes, year, number)?,
        "senate" => senate::parse(bytes, year, number)?,
        _ => anyhow::bail!("unknown chamber"),
    };
    let inserted = store::roll(pool, &roll, locator, bytes).await?;
    let action = if inserted { "stored" } else { "reused" };
    println!(
        "{chamber} {year}/{number}: {action} {} casts",
        roll.casts.len()
    );
    Ok(())
}

// Interleave sessions so a short run advances both chambers. Never guess the final roll.
async fn gaps(pool: &sqlx::PgPool, limit: i32) -> Result<Vec<(String, i32, i32)>> {
    Ok(sqlx::query_as(
        "WITH sessions AS (
        SELECT chamber,congress,session,max(number) AS last_number FROM rolls
        WHERE congress BETWEEN 107 AND $2 AND session IN (1,2) GROUP BY 1,2,3
    ), missing AS (
        SELECT s.chamber,2001+(s.congress-107)*2+s.session-1 AS year,n,
            row_number() OVER (PARTITION BY s.chamber,s.congress,s.session ORDER BY n) AS priority
        FROM sessions s CROSS JOIN LATERAL generate_series(1,least(s.last_number,9999)) AS nums(n)
        WHERE NOT EXISTS (SELECT FROM rolls r WHERE r.chamber=s.chamber
            AND r.congress=s.congress AND r.session=s.session AND r.number=n)
    ) SELECT chamber,year,n FROM missing ORDER BY priority,year,chamber LIMIT $1",
    )
    .bind(limit)
    .bind(LAST_CONGRESS)
    .fetch_all(pool)
    .await?)
}

async fn fill_gaps(pool: &sqlx::PgPool, limit: i32) -> Result<()> {
    let tasks = gaps(pool, limit).await?;
    println!(
        "Attempting {} missing roll calls within observed ranges",
        tasks.len()
    );
    let client = fetch::client()?;
    let mut failed = 0;
    for (i, (chamber, year, number)) in tasks.into_iter().enumerate() {
        if i > 0 {
            tokio::time::sleep(std::time::Duration::from_millis(300)).await;
        }
        let url = fetch::roll_url(&chamber, year, number);
        let result = async {
            let bytes = fetch::get(&client, &url).await?;
            save(pool, &chamber, year, number, &url, &bytes).await
        }
        .await;
        if let Err(error) = result {
            failed += 1;
            eprintln!("{url} remains missing: {error:#}");
        }
    }
    anyhow::ensure!(failed == 0, "{failed} rolls still missing from this batch");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sync_uses_the_outgoing_session_until_noon_eastern() {
        for (timestamp, expected) in [
            ("2027-01-01T00:00:00Z", 2026),
            ("2027-01-03T16:59:59Z", 2026),
            ("2027-01-03T17:00:00Z", 2027),
            ("2028-01-01T00:00:00Z", 2028),
        ] {
            assert_eq!(current_session_year(timestamp.parse().unwrap()), expected);
        }
    }
}
