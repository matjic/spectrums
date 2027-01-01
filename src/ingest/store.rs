use super::{Member, Roll};
use anyhow::{Result, ensure};
use sha2::{Digest, Sha256};
use sqlx::{PgPool, Postgres, Transaction, types::Json};

const PARSER_VERSION: i32 = 1;
type Tx<'a> = Transaction<'a, Postgres>;

// The current pointer and all normalized rows become visible in the same commit.
pub(super) async fn capture(
    tx: &mut Tx<'_>,
    key: &str,
    locator: &str,
    bytes: &[u8],
) -> Result<Option<i64>> {
    // Reparse unchanged roster snapshots with the expanded term window.
    let parser_version = if matches!(key, "current" | "historical") {
        3
    } else {
        PARSER_VERSION
    };
    let hash = format!("{:x}", Sha256::digest(bytes));
    sqlx::query("SELECT pg_advisory_xact_lock(hashtextextended($1,0))")
        .bind(key)
        .execute(&mut **tx)
        .await?;
    let inserted: Option<i64> = sqlx::query_scalar(
        "INSERT INTO source_versions(source_key,locator,sha256,parser_version,payload)
        VALUES($1,$2,$3,$4,$5) ON CONFLICT DO NOTHING RETURNING id",
    )
    .bind(key)
    .bind(locator)
    .bind(&hash)
    .bind(parser_version)
    .bind(bytes)
    .fetch_optional(&mut **tx)
    .await?;
    let id=match inserted {
        Some(id)=>id,
        None=>sqlx::query_scalar("SELECT id FROM source_versions WHERE source_key=$1 AND locator=$2 AND sha256=$3 AND parser_version=$4")
          .bind(key).bind(locator).bind(hash).bind(parser_version).fetch_one(&mut **tx).await?,
    };
    sqlx::query("INSERT INTO sources(source_key,version_id) VALUES($1,$2)
        ON CONFLICT(source_key) DO UPDATE SET version_id=excluded.version_id, checked_at=clock_timestamp()")
        .bind(key).bind(id).execute(&mut **tx).await?;
    Ok(inserted)
}

pub async fn roll(pool: &PgPool, r: &Roll, locator: &str, bytes: &[u8]) -> Result<bool> {
    let mut tx = pool.begin().await?;
    let key = format!("{}-{}-{}-{}", r.chamber, r.congress, r.session, r.number);
    if locator.starts_with("https://regs.datadawn.org/") {
        // Secondary imports can fill gaps, never replace a primary source.
        sqlx::query("SELECT pg_advisory_xact_lock(hashtextextended($1,0))")
            .bind(&key)
            .execute(&mut *tx)
            .await?;
        if sqlx::query_scalar::<_, bool>("SELECT EXISTS(SELECT FROM sources WHERE source_key=$1)")
            .bind(&key)
            .fetch_one(&mut *tx)
            .await?
        {
            tx.commit().await?;
            return Ok(false);
        }
    }
    let version = capture(&mut tx, &key, locator, bytes).await?;
    if let Some(id) = version {
        sqlx::query("INSERT INTO roll_records(version_id,chamber,congress,session,number,action_date,question,result,measure,amendment,description)
            VALUES($1,$2,$3,$4,$5,$6::date,$7,$8,$9,$10,$11)")
            .bind(id).bind(&r.chamber).bind(r.congress).bind(r.session).bind(r.number).bind(&r.date)
            .bind(&r.question).bind(&r.result).bind(&r.measure).bind(&r.amendment).bind(&r.description)
            .execute(&mut *tx).await?;
        sqlx::query(
            "INSERT INTO cast_records SELECT $1,c.* FROM jsonb_to_recordset($2)
          AS c(source_id text,name text,party text,state text,choice text)",
        )
        .bind(id)
        .bind(Json(&r.casts))
        .execute(&mut *tx)
        .await?;
        if r.chamber == "senate"
            && let Some(vp) = crate::tiebreakers::lookup(r.congress, r.session, r.number)
        {
            let (yes, no) = sqlx::query_as(
                "SELECT member_ayes, member_noes FROM roll_tallies WHERE version_id=$1",
            )
            .bind(id)
            .fetch_one(&mut *tx)
            .await?;
            vp.final_tally(yes, no)?;
        }
        sqlx::query("INSERT INTO party_counts SELECT * FROM party_totals WHERE version_id=$1")
            .bind(id)
            .execute(&mut *tx)
            .await?;
        if let Some(key) = r
            .measure
            .as_deref()
            .and_then(|m| super::bill_ids::identify(r.congress, m))
        {
            sqlx::query("INSERT INTO roll_bills VALUES($1,$2)")
                .bind(id)
                .bind(key)
                .execute(&mut *tx)
                .await?;
        }
    }
    tx.commit().await?;
    Ok(version.is_some())
}

pub struct Roster {
    pub key: &'static str,
    pub url: String,
    pub bytes: Vec<u8>,
    pub people: Vec<Member>,
}
pub async fn members(pool: &PgPool, rosters: &[Roster]) -> Result<()> {
    let mut tx = pool.begin().await?;
    for roster in rosters {
        ensure!(!roster.people.is_empty(), "empty roster {}", roster.key);
        let Some(id) = capture(&mut tx, roster.key, &roster.url, &roster.bytes).await? else {
            continue;
        };
        sqlx::query(
            "INSERT INTO member_records SELECT $1,m.* FROM jsonb_to_recordset($2)
            AS m(bioguide text,lis text,name text)",
        )
        .bind(id)
        .bind(Json(&roster.people))
        .execute(&mut *tx)
        .await?;
        sqlx::query("INSERT INTO term_records SELECT $1,m.bioguide,t.* FROM jsonb_to_recordset($2)
            AS m(bioguide text,terms jsonb) CROSS JOIN LATERAL jsonb_to_recordset(m.terms)
            AS t(chamber text,start_date date,end_date date,state text,district integer,party text)")
            .bind(id).bind(Json(&roster.people)).execute(&mut *tx).await?;
    }
    let unique: bool = sqlx::query_scalar(
        "SELECT count(*)=count(DISTINCT bioguide) AND count(lis)=count(DISTINCT lis) FROM members",
    )
    .fetch_one(&mut *tx)
    .await?;
    ensure!(unique, "duplicate Bioguide or LIS ID across rosters");
    tx.commit().await?;
    Ok(())
}

pub async fn status(pool: &PgPool) -> Result<()> {
    let (members, terms, rolls, casts, unmatched, versions): (i64, i64, i64, i64, i64, i64) =
        sqlx::query_as(
            "SELECT (SELECT count(*) FROM members),(SELECT count(*) FROM member_terms),
        (SELECT count(*) FROM rolls),count(*),count(*) FILTER(WHERE bioguide IS NULL),
        (SELECT count(*) FROM source_versions) FROM casts",
        )
        .fetch_one(pool)
        .await?;
    println!(
        "{members} members, {terms} terms, {rolls} rolls, {casts} casts, {unmatched} unresolved, {versions} source versions"
    );
    let (assignments, congresses, unknown, roles, bills, matched): (i64, i64, i64, i64, i64, i64) =
        sqlx::query_as(
            "SELECT count(*),count(DISTINCT congress),count(*) FILTER(WHERE m.bioguide IS NULL),
          (SELECT count(*) FROM leadership_roles), (SELECT count(*) FROM bill_records),
          (SELECT count(DISTINCT bill_id) FROM bill_neighbors)
          FROM committee_assignments c LEFT JOIN members m USING(bioguide)",
        )
        .fetch_one(pool)
        .await?;
    println!(
        "{assignments} committee assignments in {congresses} Congresses ({unknown} without member records), {roles} leadership records, {matched}/{bills} bills with related legislation"
    );
    if unmatched > 0 {
        let missing:Vec<(String,String,String,i64)>=sqlx::query_as("SELECT chamber,source_id,name,count(*) FROM casts WHERE bioguide IS NULL GROUP BY 1,2,3 ORDER BY 4 DESC, 1,2 LIMIT 10").fetch_all(pool).await?;
        for (chamber, id, name, n) in missing {
            println!("Unresolved {chamber} {id} ({name}): {n} casts");
        }
    }
    let (turns,statements):(i64,i64)=sqlx::query_as("SELECT (SELECT count(*) FROM floor_turns JOIN sources USING(version_id)), (SELECT count(*) FROM statements)+(SELECT count(*) FROM editorial_statements)").fetch_one(pool).await?;
    println!("{turns} floor candidates, {statements} published statements");
    crate::review::report(pool).await?;
    for row in super::sync::coverage(pool, None).await? {
        row.print();
    }
    let rows: Vec<(String, i32, i32, i64, i32, i64)> = sqlx::query_as(
        "SELECT chamber,congress,session,count(*),max(number),
                max(number)::bigint-count(DISTINCT number)
         FROM rolls r WHERE NOT EXISTS (SELECT FROM coverage_indexes i WHERE i.chamber=r.chamber AND i.year=2001+2*(r.congress-107)+r.session-1) GROUP BY 1,2,3 ORDER BY 2,3,1",
    )
    .fetch_all(pool)
    .await?;
    for (chamber, congress, session, count, highest, missing) in rows {
        println!(
            "{chamber} {congress}/{session}: {count} rolls, {missing} missing roll numbers in 1..={highest}"
        );
    }
    Ok(())
}
