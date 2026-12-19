use super::{current_committees, directory, directory_match, fetch, historical_committees, store};
use anyhow::{Context, Result, ensure};
use sqlx::{PgPool, types::Json};
use std::collections::BTreeSet;

#[derive(Debug, serde::Serialize)]
pub(super) struct Assignment {
    pub(super) bioguide: String,
    pub(super) chamber: String,
    pub(super) congress: i32,
    pub(super) name: String,
    pub(super) role: String,
    pub(super) code: String,
}

async fn save(
    pool: &PgPool,
    key: &str,
    url: &str,
    bytes: &[u8],
    date: &str,
    rows: &[Assignment],
) -> Result<()> {
    ensure!(!rows.is_empty(), "empty committee roster for {key}");
    let mut tx = pool.begin().await?;
    if let Some(version) = store::capture(&mut tx, key, url, bytes).await? {
        sqlx::query("INSERT INTO committee_records(version_id,bioguide,congress,chamber,code,name,role,snapshot,url)
          SELECT $1,r.bioguide,r.congress,r.chamber,r.code,r.name,r.role,$2::text::date,$3
          FROM jsonb_to_recordset($4) r(bioguide text,congress int,chamber text,code text,name text,role text)")
          .bind(version).bind(date).bind(url).bind(Json(rows)).execute(&mut *tx).await?;
    }
    tx.commit().await?;
    println!("{key}: {} assignments", rows.len());
    Ok(())
}

pub(super) async fn run(pool: &PgPool) -> Result<()> {
    let client = fetch::client()?;
    let today: String =
        sqlx::query_scalar("SELECT (now() AT TIME ZONE 'America/Chicago')::date::text")
            .fetch_one(pool)
            .await?;
    if today.as_str() >= "2025-01-03" && today.as_str() < "2027-01-03" {
        let base = "https://unitedstates.github.io/congress-legislators";
        let url = format!("{base}/committee-membership-current.json");
        let definitions = fetch::get(&client, &format!("{base}/committees-current.json")).await?;
        let membership = fetch::get(&client, &url).await?;
        let rows = current_committees::parse(&definitions, &membership)?;
        let raw = serde_json::to_vec(&(
            std::str::from_utf8(&definitions)?,
            std::str::from_utf8(&membership)?,
        ))?;
        save(pool, "committees-119", &url, &raw, &today, &rows).await?;
    }
    for congress in (112..=118).rev() {
        let (rows, date, url, raw) = historical_committees::fetch(&client, congress)
            .await
            .with_context(|| format!("committees {congress}"))?;
        save(
            pool,
            &format!("committees-{congress}"),
            &url,
            &raw,
            &date,
            &rows,
        )
        .await?;
    }
    for (congress, date) in (107..=111).zip([
        "2002-10-01",
        "2004-01-01",
        "2006-09-01",
        "2008-08-01",
        "2009-12-01",
    ]) {
        for (chamber, suffix) in [("senate", ""), ("house", "-2")] {
            let url = format!(
                "https://www.govinfo.gov/content/pkg/CDIR-{date}/html/CDIR-{date}-COMMITTEEASSIGNMENTS{suffix}.htm"
            );
            let raw = fetch::get(&client, &url).await?;
            let roster = directory_match::roster(pool, chamber, date).await?;
            let key = format!("committees-{congress}-{chamber}");
            let mut rows = vec![];
            let mut unresolved = BTreeSet::new();
            let mut seen = BTreeSet::new();
            for (label, name, role) in directory::parse(&raw, chamber)? {
                if let Some(bioguide) = roster.resolve(&label) {
                    if seen.insert((bioguide.clone(), name.clone())) {
                        rows.push(Assignment {
                            bioguide,
                            chamber: if name.starts_with("Joint ") {
                                "joint"
                            } else {
                                chamber
                            }
                            .into(),
                            congress,
                            name: name.clone(),
                            role,
                            code: name,
                        });
                    }
                } else {
                    unresolved.insert(label);
                }
            }
            if !unresolved.is_empty() {
                eprintln!("{key} omitted unresolved names: {unresolved:?}");
            }
            // Name resolution depends on the member roster as well as the directory.
            // Version the resolved rows with the source so improved matches can be replayed.
            let capture = serde_json::to_vec(
                &serde_json::json!({"directory":std::str::from_utf8(&raw)?,"assignments":rows}),
            )?;
            save(pool, &key, &url, &capture, date, &rows).await?;
        }
    }
    Ok(())
}
