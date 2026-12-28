use anyhow::{Context, Result, ensure};
use chrono::NaiveDate;
use serde::{Deserialize, Serialize};
use sqlx::{PgPool, types::Json};

#[derive(Deserialize)]
struct Legislator {
    id: Option<Identifiers>,
    #[serde(default)]
    leadership_roles: Vec<Role>,
}

#[derive(Deserialize)]
struct Identifiers {
    bioguide: Option<String>,
}

#[derive(Deserialize, Serialize)]
struct Role {
    chamber: String,
    title: String,
    #[serde(rename(deserialize = "start"))]
    start_date: NaiveDate,
    #[serde(rename(deserialize = "end"))]
    end_date: Option<NaiveDate>,
}

#[derive(Serialize)]
struct LeadershipRecord {
    bioguide: String,
    #[serde(flatten)]
    role: Role,
}

#[derive(Deserialize, Serialize)]
struct Supplement {
    bioguide: String,
    chamber: String,
    title: String,
    start_date: NaiveDate,
    end_date: Option<NaiveDate>,
    url: String,
}

fn parse(payload: &[u8]) -> Result<Vec<LeadershipRecord>> {
    let legislators: Vec<Legislator> = serde_json::from_slice(payload)?;
    let mut records = Vec::new();
    for legislator in legislators {
        if legislator.leadership_roles.is_empty() {
            continue;
        }
        let bioguide = legislator
            .id
            .and_then(|id| id.bioguide)
            .context("missing Bioguide ID for leadership roles")?;
        for role in legislator.leadership_roles {
            ensure!(
                matches!(role.chamber.as_str(), "house" | "senate")
                    && !role.title.trim().is_empty()
                    && role.end_date.is_none_or(|end| end > role.start_date),
                "invalid leadership role for {bioguide}: {} ({})",
                role.title,
                role.start_date
            );
            records.push(LeadershipRecord {
                bioguide: bioguide.clone(),
                role,
            });
        }
    }
    Ok(records)
}

pub(super) async fn run(pool: &PgPool) -> Result<()> {
    let mut supplements = Vec::new();
    for (name, payload) in [
        (
            "leadership-additions.csv",
            include_bytes!("../../data/leadership-additions.csv").as_slice(),
        ),
        (
            "leadership-corrections.csv",
            include_bytes!("../../data/leadership-corrections.csv").as_slice(),
        ),
    ] {
        for row in csv::Reader::from_reader(payload).deserialize::<Supplement>() {
            supplements.push(row.with_context(|| format!("parse {name}"))?);
        }
    }
    let mut tx = pool.begin().await?;
    let rosters: Vec<(String, i64, Vec<u8>)> = sqlx::query_as(
        "SELECT s.source_key, s.version_id, v.payload
         FROM sources s JOIN source_versions v ON v.id = s.version_id
         WHERE s.source_key IN ('current', 'historical')
         ORDER BY s.source_key
         FOR SHARE OF s",
    )
    .fetch_all(&mut *tx)
    .await?;
    ensure!(
        rosters.len() == 2,
        "import current and historical member rosters before leadership roles"
    );

    let mut inserted = 0;
    for (key, version, payload) in rosters {
        let records = parse(&payload).with_context(|| format!("parse {key} roster leadership"))?;
        inserted += sqlx::query(
            "INSERT INTO leadership_records
                (version_id, bioguide, chamber, title, start_date, end_date)
             SELECT $1, r.*
             FROM jsonb_to_recordset($2) AS r(
                bioguide text, chamber text, title text, start_date date, end_date date
             )
             WHERE r.start_date < make_date($3, 1, 3)
                AND (r.end_date IS NULL OR r.end_date > DATE '2001-01-03')
             ON CONFLICT DO NOTHING",
        )
        .bind(version)
        .bind(Json(&records))
        .bind(super::LAST_SESSION_YEAR + 1)
        .execute(&mut *tx)
        .await
        .with_context(|| format!("store {key} roster leadership"))?
        .rows_affected();
    }
    sqlx::query("TRUNCATE leadership_supplements")
        .execute(&mut *tx)
        .await?;
    sqlx::query(
        "INSERT INTO leadership_supplements
            (bioguide, chamber, title, start_date, end_date, url)
         SELECT r.*
         FROM jsonb_to_recordset($1) AS r(
            bioguide text, chamber text, title text, start_date date, end_date date, url text
         )",
    )
    .bind(Json(&supplements))
    .execute(&mut *tx)
    .await
    .context("store leadership additions and corrections")?;
    tx.commit().await?;
    println!(
        "Inserted {inserted} roster leadership records and loaded {} supplements",
        supplements.len()
    );
    Ok(())
}
