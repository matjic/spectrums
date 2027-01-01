use super::{datadawn, fetch, house_index, save, senate_index};
use anyhow::{Result, ensure};
use sqlx::PgPool;
use std::{collections::BTreeSet, time::Duration};
use tokio::task::JoinSet;

pub async fn run(
    pool: &PgPool,
    selected: Option<&str>,
    years: std::ops::RangeInclusive<i32>,
) -> Result<()> {
    let client = fetch::client()?;
    match selected {
        Some("house") => chamber(pool, &client, "house", years.clone()).await,
        Some("senate") => chamber(pool, &client, "senate", years).await,
        None => {
            let (house, senate) = tokio::join!(
                chamber(pool, &client, "house", years.clone()),
                chamber(pool, &client, "senate", years)
            );
            house.and(senate)
        }
        _ => anyhow::bail!("unknown chamber"),
    }
}

async fn chamber(
    pool: &PgPool,
    client: &reqwest::Client,
    name: &'static str,
    years: std::ops::RangeInclusive<i32>,
) -> Result<()> {
    let mut failures = 0;
    let mut active = JoinSet::new();
    let mut retry = Vec::new();
    for year in years.clone() {
        if year <= 2022 && year % 2 == 1 && years.contains(&(year + 1)) {
            let count:i64=sqlx::query_scalar("SELECT count(*) FROM coverage_indexes WHERE chamber=$1 AND year BETWEEN $2 AND $2+1")
                .bind(name).bind(year).fetch_one(pool).await?;
            if count < 2 {
                let congress = 107 + (year - 2001) / 2;
                if let Err(err) = super::bulk::download(pool, name, congress).await {
                    eprintln!(
                        "Historical archive incomplete for {name} {congress}: {err:#}. Checking official files."
                    );
                }
            }
        }
        // Immutable historical session snapshots avoid re-reading thousands of pages on resume.
        let cached: Option<Vec<i32>> = sqlx::query_scalar(
            "SELECT numbers FROM coverage_indexes WHERE chamber=$1 AND year=$2 AND year<2025",
        )
        .bind(name)
        .bind(year)
        .fetch_optional(pool)
        .await?;
        let fresh = cached.is_none();
        let mut secondary = false;
        let result = if let Some(numbers) = cached {
            if year <= 2022 {
                super::bulk::verify_numbers(name, year, &numbers)?;
            }
            Ok(numbers)
        } else if name == "house" {
            house_index::numbers(client, year).await
        } else {
            match senate_index::numbers(client, year).await {
                Err(error) if datadawn::denied(&error, year) => {
                    eprintln!("Senate {year} index denied, checking DataDawn");
                    secondary = true;
                    datadawn::numbers(client, year).await
                }
                result => result,
            }
        };
        let numbers = match result {
            Ok(n) if !n.is_empty() => n,
            other => {
                eprintln!("{name} {year} unavailable index: {other:?}");
                failures += 1;
                continue;
            }
        };
        let missing = match if secondary {
            record_source_index(pool, name, year, &numbers, "DataDawn").await
        } else if fresh {
            record_index(pool, name, year, &numbers).await
        } else {
            missing_numbers(pool, name, year, &numbers).await
        } {
            Ok(missing) => missing,
            Err(err) => {
                eprintln!("{name} {year} index skipped: {err:#}");
                failures += 1;
                continue;
            }
        };
        println!(
            "{name} {year}: {} indexed, {} to import",
            numbers.len(),
            missing.len()
        );
        let mut previous_failures = retry.len();
        for number in missing {
            if active.len() >= 4 {
                finish(&mut active, &mut retry).await?;
                if retry.len() >= previous_failures + 6 {
                    eprintln!("{name} {year}: cooling down after repeated errors");
                    tokio::time::sleep(Duration::from_secs(120)).await;
                    previous_failures = retry.len();
                }
            }
            let pool = pool.clone();
            let client = client.clone();
            active.spawn(async move {
                let url = fetch::roll_url(name, year, number);
                let result = download(&pool, &client, name, year, number, &url).await;
                if let Err(err) = result {
                    eprintln!("Failed {url}: {err:#}");
                    return Some((year, number));
                }
                None
            });
            tokio::time::sleep(Duration::from_millis(115)).await;
        }
    }
    while !active.is_empty() {
        finish(&mut active, &mut retry).await?;
    }
    // A short interruption shouldn't require rerunning index discovery.
    // Avoid another bulk fetch if the provider is unavailable.
    if retry.len() > 32 {
        failures += retry.len();
    } else if !retry.is_empty() {
        println!("{name}: retrying {} failed downloads serially", retry.len());
        tokio::time::sleep(Duration::from_secs(5)).await;
        for (year, number) in retry {
            tokio::time::sleep(Duration::from_millis(500)).await;
            let url = fetch::roll_url(name, year, number);
            if let Err(err) = download(pool, client, name, year, number, &url).await {
                eprintln!("Missing {url}: {err:#}");
                failures += 1;
            }
        }
    }
    let mut rows = coverage(pool, Some(name)).await?;
    rows.retain(|row| years.contains(&row.year));
    for row in &rows {
        row.print();
    }
    ensure!(failures == 0, "{name}: {failures} index or roll errors");
    ensure!(
        rows.len() == years.count() && rows.iter().all(|r| r.missing == 0),
        "{name}: incomplete vote coverage"
    );
    Ok(())
}

#[derive(sqlx::FromRow)]
pub(super) struct Coverage {
    chamber: String,
    year: i32,
    origin: String,
    indexed: i64,
    pub(super) missing: i64,
}

impl Coverage {
    pub(super) fn print(&self) {
        println!(
            "{} {}: {} of {} indexed rolls stored, {} missing ({})",
            self.chamber,
            self.year,
            self.indexed - self.missing,
            self.indexed,
            self.missing,
            self.origin
        );
    }
}
pub(super) async fn coverage(pool: &PgPool, chamber: Option<&str>) -> Result<Vec<Coverage>> {
    Ok(sqlx::query_as(
        "SELECT i.chamber, i.year,i.origin, count(*) AS indexed,
        count(*) FILTER (WHERE r.version_id IS NULL) AS missing
        FROM coverage_indexes i CROSS JOIN LATERAL unnest(i.numbers) AS n(number)
        LEFT JOIN rolls r ON r.chamber=i.chamber AND r.congress=107+(i.year-2001)/2
            AND r.session=1+(i.year-2001)%2 AND r.number=n.number
        WHERE ($1::text IS NULL OR i.chamber=$1)
        GROUP BY i.chamber,i.year,i.origin ORDER BY i.year,i.chamber",
    )
    .bind(chamber)
    .fetch_all(pool)
    .await?)
}

async fn download(
    pool: &PgPool,
    client: &reqwest::Client,
    name: &str,
    year: i32,
    number: i32,
    url: &str,
) -> Result<()> {
    match fetch::get(client, url).await {
        Err(error) if name == "senate" && datadawn::denied(&error, year) => {
            eprintln!("Senate {year}/{number} denied, checking DataDawn");
            datadawn::download(pool, client, year, number).await
        }
        result => save(pool, name, year, number, url, &result?).await,
    }
}

async fn finish(
    active: &mut JoinSet<Option<(i32, i32)>>,
    retry: &mut Vec<(i32, i32)>,
) -> Result<()> {
    if let Some(pair) = active.join_next().await.expect("nonempty vote task set")? {
        retry.push(pair);
    }
    Ok(())
}

pub(super) async fn record_index(
    pool: &PgPool,
    name: &str,
    year: i32,
    numbers: &[i32],
) -> Result<Vec<i32>> {
    record_source_index(pool, name, year, numbers, "official").await
}

pub(super) async fn record_source_index(
    pool: &PgPool,
    name: &str,
    year: i32,
    numbers: &[i32],
    origin: &str,
) -> Result<Vec<i32>> {
    ensure!(
        !numbers.is_empty()
            && numbers.iter().all(|n| *n > 0)
            && numbers.windows(2).all(|w| w[0] < w[1]),
        "invalid roll index"
    );

    let affected = sqlx::query(
        "INSERT INTO vote_indexes(chamber,year,numbers,origin) VALUES ($1,$2,$3,$4)
        ON CONFLICT(chamber,year) DO UPDATE SET numbers=excluded.numbers,
        origin=excluded.origin,checked_at=clock_timestamp()
        WHERE vote_indexes.numbers <@ excluded.numbers",
    )
    .bind(name)
    .bind(year)
    .bind(numbers)
    .bind(origin)
    .execute(pool)
    .await?
    .rows_affected();
    ensure!(
        affected == 1,
        "{name} {year} index lost previously listed rolls"
    );
    missing_numbers(pool, name, year, numbers).await
}

async fn missing_numbers(
    pool: &PgPool,
    name: &str,
    year: i32,
    numbers: &[i32],
) -> Result<Vec<i32>> {
    let stored: Vec<i32> = sqlx::query_scalar(
        "SELECT number FROM rolls WHERE chamber=$1 AND congress=$2 AND session=$3",
    )
    .bind(name)
    .bind(107 + (year - 2001) / 2)
    .bind(1 + (year - 2001) % 2)
    .fetch_all(pool)
    .await?;
    let seen: BTreeSet<_> = stored.into_iter().collect();
    Ok(numbers
        .iter()
        .copied()
        .filter(|n| !seen.contains(n))
        .collect())
}
