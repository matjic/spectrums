use super::{bill_ids, billparse, fetch};
use anyhow::{Context, Result, ensure};
use regex::Regex;
use sha2::{Digest, Sha256};
use sqlx::PgPool;
use std::{
    collections::HashSet,
    io::{Cursor, Read},
    path::Path,
};

const TYPES: [&str; 8] = [
    "hr", "s", "hjres", "sjres", "hres", "sres", "hconres", "sconres",
];

// A newly stored roll may already have a link, even if we have never
// fetched that measure or if it changed since the previous vote.
pub(super) async fn pending_bills(pool: &PgPool, year: i32) -> Result<(Vec<i64>, Vec<String>)> {
    let congress = (year - 1789) / 2 + 1;
    let session = (year - 1789) % 2 + 1;
    let rows: Vec<(i64, String)> = sqlx::query_as(
        "SELECT r.version_id, r.measure FROM rolls r
         JOIN source_versions v ON v.id=r.version_id
         LEFT JOIN roll_bills rb ON rb.version_id=r.version_id
         LEFT JOIN bill_records b ON b.id=rb.bill_id
         WHERE r.congress=$1 AND r.session=$2 AND r.measure IS NOT NULL
         AND (b.id IS NULL OR v.captured_at > b.checked_at)",
    )
    .bind(congress)
    .bind(session)
    .fetch_all(pool)
    .await?;
    Ok(rows
        .into_iter()
        .filter_map(|(version, measure)| {
            bill_ids::identify(congress, &measure).map(|id| (version, id))
        })
        .unzip())
}

pub async fn sync_session(pool: &PgPool, year: i32) -> Result<usize> {
    let (versions, ids) = pending_bills(pool, year).await?;
    let congress = (year - 1789) / 2 + 1;
    if ids.is_empty() {
        return Ok(0);
    }
    let client = fetch::client()?;
    let mut metadata = Vec::new();
    for id in ids.iter().collect::<std::collections::BTreeSet<_>>() {
        let mut parts = id.split('-');
        let (_, Some(kind), Some(number)) = (parts.next(), parts.next(), parts.next()) else {
            anyhow::bail!("invalid bill ID {id}");
        };
        let url = format!(
            "https://www.govinfo.gov/bulkdata/BILLSTATUS/{congress}/{kind}/BILLSTATUS-{congress}{kind}{number}.xml"
        );
        let raw = fetch::get(&client, &url).await?;
        let bill = billparse::xml(&raw)?;
        ensure!(
            bill.id == *id && !bill.title.trim().is_empty(),
            "incorrect record for {id}"
        );
        metadata.push((bill, url, format!("{:x}", Sha256::digest(&raw))));
    }
    let mut tx = pool.begin().await?;
    let mut rebuild_neighbors = false;
    for (bill, locator, sha256) in metadata {
        let previous: Option<(String, Option<String>)> =
            sqlx::query_as("SELECT title, summary FROM bill_records WHERE id = $1")
                .bind(&bill.id)
                .fetch_optional(&mut *tx)
                .await?;
        rebuild_neighbors |= previous
            .as_ref()
            .is_none_or(|(title, summary)| title != &bill.title || summary != &bill.summary);
        sqlx::query("INSERT INTO bill_records(id,title,area,subjects,summary,locator,sha256)
            VALUES($1,$2,$3,$4,$5,$6,$7)
            ON CONFLICT(id) DO UPDATE SET title=excluded.title, area=excluded.area, subjects=excluded.subjects,
                summary=excluded.summary, locator=excluded.locator, sha256=excluded.sha256, checked_at=clock_timestamp()")
            .bind(bill.id).bind(bill.title).bind(bill.area).bind(bill.subjects).bind(bill.summary)
            .bind(locator).bind(sha256).execute(&mut *tx).await?;
    }
    let linked = versions.len();
    sqlx::query("INSERT INTO roll_bills SELECT * FROM unnest($1::bigint[],$2::text[]) ON CONFLICT DO NOTHING")
        .bind(versions).bind(ids).execute(&mut *tx).await?;
    if rebuild_neighbors {
        crate::ideas::rebuild_in(&mut tx).await?;
    }
    tx.commit().await?;
    Ok(linked)
}
async fn link(pool: &PgPool) -> Result<()> {
    let rows: Vec<(i64, i32, String)> =
        sqlx::query_as("SELECT version_id,congress,measure FROM rolls WHERE measure IS NOT NULL")
            .fetch_all(pool)
            .await?;
    let (ids, keys): (Vec<_>, Vec<_>) = rows
        .into_iter()
        .filter_map(|(v, c, m)| bill_ids::identify(c, &m).map(|id| (v, id)))
        .unzip();
    sqlx::query("INSERT INTO roll_bills SELECT * FROM unnest($1::bigint[],$2::text[]) ON CONFLICT DO NOTHING").bind(ids).bind(keys).execute(pool).await?;
    Ok(())
}

pub async fn run(pool: &PgPool, dir: Option<&str>) -> Result<()> {
    link(pool).await?;
    let client = reqwest::Client::builder()
        .https_only(true)
        .timeout(std::time::Duration::from_secs(240))
        .user_agent("spectrums/0.1")
        .build()?;
    let mut errors = 0;
    let current = (super::sync_end_year()? - 1789) / 2 + 1;
    for c in (107..=super::LAST_CONGRESS).rev() {
        let needed: HashSet<String> = sqlx::query_scalar(
            "SELECT DISTINCT bill_id FROM rolls JOIN roll_bills USING(version_id)
             LEFT JOIN bill_records b ON b.id=bill_id
             WHERE congress=$1 AND (b.id IS NULL OR congress=$2)",
        )
        .bind(c)
        .bind(current)
        .fetch_all(pool)
        .await?
        .into_iter()
        .collect();
        if needed.is_empty() {
            continue;
        }
        let mut count = 0;
        let kinds = if c >= 116 { &TYPES[..] } else { &[""][..] };
        for kind in kinds {
            let (url, file) = if c >= 116 {
                if !needed
                    .iter()
                    .any(|k| k.starts_with(&format!("{c}-{kind}-")))
                {
                    continue;
                }
                let name = format!("BILLSTATUS-{c}-{kind}.zip");
                (
                    format!("https://www.govinfo.gov/bulkdata/BILLSTATUS/{c}/{kind}/{name}"),
                    name,
                )
            } else {
                (
                    format!("https://s3.amazonaws.com/pp-projects-static/congress/bills/{c}.zip"),
                    format!("spectrums-bills{c}.zip"),
                )
            };
            let bytes = if let Some(dir) = dir {
                std::fs::read(Path::new(dir).join(&file)).map_err(anyhow::Error::from)
            } else {
                fetch::get_large(&client, &url).await
            };
            let result=async {
                let mut archive=zip::ZipArchive::new(Cursor::new(bytes?))?;
                let re=Regex::new(&format!(r"(?:^|/)bills/([a-z]+)/([a-z]+)([0-9]+)/data\.json$|^BILLSTATUS-{c}([a-z]+)([0-9]+)\.xml$"))?;
                let mut tx=pool.begin().await?;
                let mut added=0;
                for i in 0..archive.len(){
                    let mut entry=archive.by_index(i)?;
                    if entry.name().contains("__MACOSX"){continue;}
                    let Some(caps)=re.captures(entry.name()) else{continue};
                    let (t,n)=if let Some(t)=caps.get(4){(t.as_str(),&caps[5])}else{(&caps[2],&caps[3])};
                    let id=format!("{c}-{t}-{n}");
                    if !needed.contains(&id){continue;}
                    let locator=if c>=116 {format!("https://www.govinfo.gov/bulkdata/BILLSTATUS/{c}/{t}/{}",entry.name())}else{url.clone()};
                    ensure!(entry.size() < 64*1024*1024,"oversize bill {id}");
                    let mut raw=Vec::new();
                    (&mut entry).take(64*1024*1024).read_to_end(&mut raw)?;
                    let parsed=if c>=116{billparse::xml(&raw)}else{billparse::json(&raw)};
                    let b=match parsed{Ok(b)=>b,Err(e)=>{eprintln!("{id}: {e:#}");errors+=1;continue;}};
                    ensure!(b.id==id && !b.title.trim().is_empty(),"incorrect record for {id}");
                    sqlx::query("INSERT INTO bill_records(id,title,area,subjects,summary,locator,sha256) VALUES($1,$2,$3,$4,$5,$6,$7)
                    ON CONFLICT(id) DO UPDATE SET title=excluded.title,area=excluded.area,subjects=excluded.subjects,summary=excluded.summary,locator=excluded.locator,sha256=excluded.sha256,checked_at=clock_timestamp()")
                    .bind(id).bind(b.title).bind(b.area).bind(b.subjects).bind(b.summary).bind(locator).bind(format!("{:x}",Sha256::digest(&raw))).execute(&mut *tx).await?;
                    added+=1;
                }
                tx.commit().await?;
                Ok::<_,anyhow::Error>(added)
            }.await.with_context(||format!("load {file}"));
            match result {
                Ok(n) => count += n,
                Err(e) => {
                    errors += 1;
                    eprintln!("{e:#}");
                }
            }
        }
        println!(
            "Congress {c}: {count} of {} targeted measures loaded",
            needed.len()
        );
    }
    let stats:(i64,i64,i64)=sqlx::query_as("SELECT count(distinct bill_id),count(distinct b.id),count(b.id) FROM rolls JOIN roll_bills USING(version_id) LEFT JOIN bill_records b ON b.id=bill_id").fetch_one(pool).await?;
    println!(
        "{} of {} distinct measures matched, {} roll calls linked",
        stats.1, stats.0, stats.2
    );
    ensure!(errors == 0, "{errors} import errors");
    Ok(())
}
