use super::{cues, members, procedure};
use serde_json::{Value, json};
use sqlx::PgPool;
use std::collections::HashMap;

// Triage is computed from current sources. It never creates a decision.
pub fn classify(body: &str, matches: usize) -> (&'static str, Vec<&'static str>) {
    if let Some(reason) = procedure::routine(body) {
        return ("procedural", vec![reason]);
    }
    let mut reasons = cues::concerns(body);
    match matches {
        0 => reasons.push("No House member matched this speaker and date"),
        1 => (),
        _ => reasons.push("Several members could match this speaker"),
    }
    if reasons.is_empty() {
        (
            "standard",
            vec![
                "One roster match and no recognized ambiguity. This is not a verified attribution.",
            ],
        )
    } else {
        ("attention", reasons)
    }
}

#[derive(sqlx::FromRow)]
struct Entry {
    version_id: i64,
    ordinal: i32,
    event_date: String,
    speaker: String,
    page: String,
    body: String,
    status: String,
    revision: i32,
}
pub async fn queue(pool: &PgPool, pending_only: bool) -> anyhow::Result<Vec<Value>> {
    let turns = sqlx::query_as::<_, Entry>(
        "SELECT version_id,ordinal,event_date,speaker,page,body,status,revision
        FROM review_queue WHERE (NOT $1 OR revision=0) ORDER BY event_date DESC,version_id,ordinal",
    )
    .bind(pending_only)
    .fetch_all(pool)
    .await?;
    let mut result = Vec::with_capacity(turns.len());
    let mut last_date = String::new();
    let mut roster = Vec::new();
    let mut counts = HashMap::new();
    for t in turns {
        if t.event_date != last_date {
            roster = members::roster(pool, &t.event_date).await?;
            last_date.clone_from(&t.event_date);
            counts.clear();
        }
        // Speaker labels include state qualifiers. Cache per label and date, never per surname alone.
        let opening = t.body.splitn(3, '.').take(2).collect::<Vec<_>>().join(".");
        let matches = *counts
            .entry((t.speaker.clone(), opening))
            .or_insert_with(|| {
                let matches = members::matcher(&t.speaker, &t.body);
                roster.iter().filter(|m| matches(m)).count()
            });
        let (category, reasons) = classify(&t.body, matches);
        result.push(
            json!({"version":t.version_id,"ordinal":t.ordinal,"date":t.event_date,
            "page":t.page,"speaker":t.speaker,"status":t.status,"revision":t.revision,
            "preview":t.body.chars().take(180).collect::<String>(),
            "triage":category,"reasons":reasons,"topics":super::topics::detect(&t.body)}),
        );
    }
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn ambiguous_members_need_review_but_procedure_never_assigns_a_position() {
        for count in [0, 2] {
            assert_eq!(
                classify("Mr. LEE. I support H.R. 123.", count).0,
                "attention"
            );
            assert_eq!(
                classify("Mr. LEE. I demand a recorded vote.", count).0,
                "procedural"
            );
        }
        assert_eq!(classify("Mr. LEE. I support H.R. 123.", 1).0, "standard");
        assert_eq!(
            classify("Mr. LEE. I would have voted yes.", 1).0,
            "attention"
        );
    }
}
