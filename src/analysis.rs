use axum::{
    Json, Router,
    extract::{Path, Query, State},
    http::StatusCode,
    routing::get,
};
use serde::Deserialize;
use serde_json::Value;
use sqlx::PgPool;

pub fn routes(pool: PgPool) -> Router {
    let mut router = Router::new().route("/archive/analysis/{id}", get(analysis));
    if std::env::var("SPECTRUM_EXPORT").as_deref() == Ok("1") {
        router = router.route("/archive/analysis-export/{id}", get(analysis_export));
    }
    router.with_state(pool)
}

#[derive(Deserialize)]
struct AnalysisQuery {
    peer: Option<String>,
}

async fn analysis(
    State(pool): State<PgPool>,
    Path(id): Path<String>,
    Query(query): Query<AnalysisQuery>,
) -> Result<Json<Value>, (StatusCode, &'static str)> {
    analysis_payload(&pool, id, query.peer, false, None).await
}

#[derive(Deserialize)]
struct ExportQuery {
    year: Option<i32>,
}

async fn analysis_export(
    State(pool): State<PgPool>,
    Path(id): Path<String>,
    Query(query): Query<ExportQuery>,
) -> Result<Json<Value>, (StatusCode, &'static str)> {
    analysis_payload(&pool, id, None, true, query.year).await
}

async fn analysis_payload(
    pool: &PgPool,
    id: String,
    peer: Option<String>,
    include_rolls: bool,
    year: Option<i32>,
) -> Result<Json<Value>, (StatusCode, &'static str)> {
    sqlx::query_scalar(ANALYSIS_SQL)
        .bind(id)
        .bind(peer)
        .bind(include_rolls)
        .bind(year)
        .fetch_one(pool)
        .await
        .map(Json)
        .map_err(|error| {
            eprintln!("Archive analysis query failed: {error}");
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                "Archive analysis query failed",
            )
        })
}

// Look up the selected legislator through the cast source index.
const ANALYSIS_SQL: &str = "
WITH member_ids AS (
    SELECT bioguide, 'house' AS chamber, bioguide AS source_id FROM members
    WHERE bioguide IN ($1, $2)
    UNION ALL
    SELECT bioguide, 'senate', lis FROM members
    WHERE bioguide IN ($1, $2) AND lis IS NOT NULL
),
selected AS (
    SELECT c.version_id, c.source_id, c.party,
           r.chamber, 1787 + 2 * r.congress + r.session - 1 AS year,
           lower(btrim(c.choice)) AS choice,
           CASE
               WHEN lower(btrim(c.party)) IN ('d', 'democrat', 'democratic')
                   THEN 'D'
               WHEN lower(btrim(c.party)) IN ('r', 'republican')
                   THEN 'R'
           END AS party_bloc
    FROM member_ids m
    JOIN cast_records c USING (source_id)
    JOIN rolls r ON r.version_id = c.version_id AND r.chamber = m.chamber
    WHERE m.bioguide = $1 AND ($4::int IS NULL OR 1787 + 2 * r.congress + r.session - 1 = $4)
),
comparisons AS (
    SELECT s.year, s.chamber, s.party, s.choice, s.source_id, s.version_id,
           s.choice IN ('yea', 'aye') AS votes_yes,
           bloc.yes_count - (s.choice IN ('yea', 'aye'))::integer
             - bloc.no_count + (s.choice IN ('nay', 'no'))::integer AS party_margin,
           lower(btrim(peer.choice)) IN ('yea', 'aye', 'nay', 'no') AS shared,
           lower(btrim(peer.choice)) IN ('yea', 'aye') AS peer_yes
    FROM selected s
    LEFT JOIN member_ids p ON p.bioguide = $2 AND p.chamber = s.chamber
        AND p.source_id <> s.source_id
    LEFT JOIN cast_records peer ON peer.version_id = s.version_id
        AND peer.source_id = p.source_id
    LEFT JOIN party_counts bloc ON bloc.version_id = s.version_id AND bloc.party = s.party_bloc
        AND s.choice IN ('yea', 'aye', 'nay', 'no')
),
years AS (
    SELECT year, chamber, party, source_id, count(*) AS recorded,
           count(*) FILTER (WHERE choice <> 'not voting') AS participated,
           count(*) FILTER (WHERE party_margin <> 0) AS party_comparable,
           count(*) FILTER (WHERE party_margin <> 0 AND votes_yes = (party_margin > 0)) AS party_agree,
           count(*) FILTER (WHERE choice IN ('yea', 'aye', 'nay', 'no') AND shared) AS shared,
           count(*) FILTER (WHERE choice IN ('yea', 'aye', 'nay', 'no')
                            AND shared AND votes_yes = peer_yes) AS agree,
           coalesce(array_agg(version_id::text ORDER BY version_id) FILTER (
               WHERE $3 AND choice IN ('yea', 'aye')), ARRAY[]::text[]) AS yes_rolls,
           coalesce(array_agg(version_id::text ORDER BY version_id) FILTER (
               WHERE $3 AND choice IN ('nay', 'no')), ARRAY[]::text[]) AS no_rolls
    FROM comparisons
    GROUP BY year, chamber, party, source_id
)
SELECT jsonb_build_object('years', coalesce(
    jsonb_agg(
        CASE WHEN $3 THEN to_jsonb(years)
        ELSE to_jsonb(years) - 'source_id' - 'yes_rolls' - 'no_rolls' END
        ORDER BY year, chamber, party), '[]'::jsonb
))
FROM years";
