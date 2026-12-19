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
    for c in (107..=119).rev() {
        let needed:HashSet<String>=sqlx::query_scalar::<_,String>("SELECT DISTINCT bill_id FROM rolls JOIN roll_bills USING(version_id) LEFT JOIN bill_records b ON b.id=bill_id WHERE congress=$1 AND (b.id IS NULL OR $1=119)").bind(c).fetch_all(pool).await?.into_iter().collect();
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
