// Automated screening and replay of source-bound AI reviews. Never replace an editor's revision.
use super::{members, topics, triage};
use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use sqlx::{PgPool, types::Json};
use std::collections::HashMap;

const AI: &str = "Spectrums AI/section702-v1";
const RULES: &str = "Spectrums rules/v1";

#[derive(Deserialize)]
struct Batch {
    source_url: String,
    source_sha256: String,
    decisions: Vec<Review>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Review {
    ordinal: i32,
    turn_sha256: String,
    status: String,
    member_id: Option<String>,
    summary: String,
    note: String,
}
#[derive(sqlx::FromRow)]
struct Item {
    version_id: i64,
    ordinal: i32,
    url: String,
    sha256: String,
    event_date: String,
    speaker: String,
    body: String,
    revision: i32,
}
#[derive(Serialize)]
struct Outcome<'a> {
    ordinal: i32,
    revision: i32,
    reviewer: &'static str,
    status: &'static str,
    member_id: Option<&'a str>,
    member_name: Option<&'a str>,
    summary: &'a str,
    note: String,
}

fn screen<'a>(
    item: &Item,
    roster: &'a [members::Member],
    batch: &'a Batch,
    review: Option<&'a Review>,
) -> Outcome<'a> {
    let mut result = Outcome {
        ordinal: item.ordinal,
        revision: item.revision,
        reviewer: RULES,
        status: "deferred",
        member_id: None,
        member_name: None,
        summary: "",
        note: String::new(),
    };
    let matches = members::matcher(&item.speaker, &item.body);
    let candidates: Vec<_> = roster.iter().filter(|m| matches(m)).collect();
    if item.url == batch.source_url {
        let Some(d) = review else {
            result.note = "Reserved for the curated publication.".into();
            return result;
        };
        if item.sha256 != batch.source_sha256
            || format!("{:x}", Sha256::digest(item.body.as_bytes())) != d.turn_sha256
        {
            result.note = "Source or turn changed since the AI review.".into();
            return result;
        }
        if d.status == "approved" {
            let Some(m) = candidates
                .iter()
                .find(|m| Some(&m.id) == d.member_id.as_ref())
            else {
                result.note = "Reviewed attribution does not match the dated roster.".into();
                return result;
            };
            result.member_id = Some(&m.id);
            result.member_name = Some(&m.name);
            result.summary = &d.summary;
            result.status = "approved";
        } else if d.status == "rejected" {
            result.status = "rejected";
        }
        result.reviewer = AI;
        result.note = d.note.clone();
        return result;
    }

    let (category, reasons) = triage::classify(&item.body, candidates.len());
    result.note = reasons.join(". ");
    match (category, candidates.as_slice()) {
        ("procedural", _) => result.status = "rejected",
        ("standard", [member])
            if item.body.split_whitespace().count() >= 45
                && !topics::detect(&item.body).is_empty() =>
        {
            result.status = "approved";
            result.member_id = Some(&member.id);
            result.member_name = Some(&member.name);
            result.summary = "Floor remarks in the Congressional Record.";
            result.note="Source link only. Unique dated roster match and a recognized topic. No stance inferred.".into();
        }
        ("standard", _) => {
            result.note = "Insufficient subject or context for automatic indexing.".into()
        }
        _ => (),
    }
    result
}

fn reviewed() -> Result<Batch> {
    let b: Batch = serde_json::from_str(include_str!("../../data/section702-reviews.json"))?;
    let mut seen = std::collections::HashSet::new();
    for d in &b.decisions {
        ensure!(
            d.ordinal > 0
                && seen.insert(d.ordinal)
                && d.turn_sha256.len() == 64
                && !d.note.trim().is_empty(),
            "Invalid review {}",
            d.ordinal
        );
        ensure!(
            match d.status.as_str() {
                "approved" => d.member_id.is_some() && !d.summary.trim().is_empty(),
                "rejected" | "deferred" => d.member_id.is_none() && d.summary.is_empty(),
                _ => false,
            },
            "Inconsistent review {}",
            d.ordinal
        );
    }
    Ok(b)
}

pub async fn run(pool: &PgPool, only: Option<i64>) -> Result<()> {
    let batch = reviewed()?;
    let indexed: HashMap<_, _> = batch.decisions.iter().map(|d| (d.ordinal, d)).collect();
    // Bound work to one document at a time. Retry machine holds when the roster arrives.
    let ids:Vec<i64>=sqlx::query_scalar("SELECT DISTINCT version_id FROM review_queue
        WHERE ($1::bigint IS NULL OR version_id=$1) AND status IN ('pending','deferred') ORDER BY version_id")
        .bind(only).fetch_all(pool).await?;
    let mut total = 0;
    for id in ids {
        let items=sqlx::query_as::<_,Item>("SELECT q.version_id,q.ordinal,q.url,q.sha256,q.event_date,q.speaker,q.body,q.revision
            FROM review_queue q LEFT JOIN latest_reviews r USING(version_id,ordinal)
            WHERE q.version_id=$1 AND (q.status='pending' OR (q.status='deferred' AND r.reviewer=$2)) ORDER BY q.ordinal")
            .bind(id).bind(RULES).fetch_all(pool).await?;
        let Some(first) = items.first() else { continue };
        let roster = members::roster(pool, &first.event_date).await?;
        let decisions: Vec<_> = items
            .iter()
            .map(|t| screen(t, &roster, &batch, indexed.get(&t.ordinal).copied()))
            .collect();
        let mut tx = pool.begin().await?;
        sqlx::query("SELECT source_key FROM sources WHERE version_id=$1 OR source_key='section-702-statements' ORDER BY source_key FOR UPDATE")
            .bind(first.version_id).execute(&mut *tx).await?;
        let changed=sqlx::query("INSERT INTO review_decisions(version_id,ordinal,revision,reviewer,status,member_id,member_name,summary,note)
            SELECT q.version_id,q.ordinal,q.revision+1,d.reviewer,d.status,d.member_id,d.member_name,d.summary,d.note
            FROM review_queue q JOIN jsonb_to_recordset($2) AS d(ordinal integer,revision integer,reviewer text,status text,member_id text,member_name text,summary text,note text)
              ON q.ordinal=d.ordinal AND q.revision=d.revision
            WHERE q.version_id=$1 AND (q.status,q.note) IS DISTINCT FROM (d.status,d.note)
            ON CONFLICT DO NOTHING")
            .bind(id).bind(Json(&decisions)).execute(&mut *tx).await?;
        tx.commit().await?;
        total += changed.rows_affected();
    }
    println!("Automatic review: {total} new decisions");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn reviewed_batch_is_complete_and_pinned() {
        let b = reviewed().unwrap();
        assert_eq!(b.decisions.len(), 113);
        assert_eq!(
            b.decisions
                .iter()
                .filter(|d| d.status == "approved")
                .count(),
            47
        );
        let mut item = Item {
            version_id: 1,
            ordinal: 1,
            url: b.source_url.clone(),
            sha256: b.source_sha256.clone(),
            event_date: "2024-04-12".into(),
            speaker: "EXAMPLE".into(),
            body: "changed".into(),
            revision: 0,
        };
        let mut d: Review = serde_json::from_str(r#"{"ordinal":1,"turn_sha256":"","status":"rejected","member_id":null,"summary":"","note":"test"}"#).unwrap();
        assert_eq!(screen(&item, &[], &b, Some(&d)).status, "deferred");
        item.sha256.clear();
        d.turn_sha256 = format!("{:x}", Sha256::digest(item.body.as_bytes()));
        assert_eq!(screen(&item, &[], &b, Some(&d)).status, "deferred");
    }
}
