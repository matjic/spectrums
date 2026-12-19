use serde_json::Value;
use sqlx::PgPool;

/// Recorded House votes from the accepted source snapshots for this member and date.
pub async fn votes(pool: &PgPool, date: &str, member_id: &str) -> anyhow::Result<Value> {
    Ok(sqlx::query_scalar(
        "SELECT COALESCE(jsonb_agg(jsonb_build_object(
            'number', r.number, 'question', r.question, 'measure', r.measure,
            'amendment', r.amendment, 'result', r.result, 'choice', c.choice,
            'source_url', CASE WHEN v.locator LIKE 'https://clerk.house.gov/evs/%'
                THEN v.locator END
        ) ORDER BY r.number), '[]'::jsonb)
        FROM casts c JOIN roll_records r USING (version_id)
        JOIN source_versions v ON v.id = r.version_id
        WHERE r.chamber = 'house' AND r.action_date = $1::date AND c.bioguide = $2",
    )
    .bind(date)
    .bind(member_id)
    .fetch_one(pool)
    .await?)
}
