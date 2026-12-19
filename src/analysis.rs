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
    Router::new()
        .route("/archive/analysis/{id}", get(analysis))
        .with_state(pool)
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
    sqlx::query_scalar(ANALYSIS_SQL)
        .bind(id)
        .bind(query.peer)
        .fetch_one(&pool)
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
    WHERE m.bioguide = $1
),
comparisons AS (
    SELECT s.year, s.chamber, s.party, s.choice,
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
    SELECT year, chamber, party, count(*) AS recorded,
           count(*) FILTER (WHERE choice <> 'not voting') AS participated,
           count(*) FILTER (WHERE party_margin <> 0) AS party_comparable,
           count(*) FILTER (WHERE party_margin <> 0 AND votes_yes = (party_margin > 0)) AS party_agree,
           count(*) FILTER (WHERE choice IN ('yea', 'aye', 'nay', 'no') AND shared) AS shared,
           count(*) FILTER (WHERE choice IN ('yea', 'aye', 'nay', 'no')
                            AND shared AND votes_yes = peer_yes) AS agree
    FROM comparisons
    GROUP BY year, chamber, party
)
SELECT jsonb_build_object('years', coalesce(
    jsonb_agg(to_jsonb(years) ORDER BY year, chamber, party), '[]'::jsonb
))
FROM years";
