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
        .route(
            "/archive/ideas",
            get(|| async { crate::page(include_str!("ideas.html"), true) }),
        )
        .route("/archive/ideas/search", get(search))
        .route("/archive/ideas/{id}", get(bill))
        .with_state(pool)
}

type Response = Result<Json<Value>, (StatusCode, &'static str)>;

#[derive(Deserialize)]
struct SearchQuery {
    q: String,
}

async fn search(State(pool): State<PgPool>, Query(query): Query<SearchQuery>) -> Response {
    let query = query.q.trim();
    if query.is_empty() {
        return Ok(Json(Value::Array(Vec::new())));
    }
    sqlx::query_scalar(
        "WITH search AS (
             SELECT regexp_replace(lower($1), '[^a-z0-9]', '', 'g') AS number,
                    plainto_tsquery('english', $1) AS keywords
         ), matches AS (
             SELECT b.id, b.title, b.area,
                 CASE
                     WHEN replace(b.id, '-', '') = s.number THEN 0
                     WHEN split_part(b.id, '-', 2) || split_part(b.id, '-', 3)
                          = s.number THEN 1
                     ELSE 2
                 END AS priority,
                 ts_rank(doc.text, s.keywords) AS rank,
                 split_part(b.id, '-', 1)::int AS congress
             FROM bill_records b CROSS JOIN search s
             CROSS JOIN LATERAL (
                 SELECT to_tsvector('english', concat_ws(' ', b.title, b.area,
                     array_to_string(b.subjects, ' '))) AS text
             ) doc
             WHERE replace(b.id, '-', '') = s.number
                 OR split_part(b.id, '-', 2) || split_part(b.id, '-', 3) = s.number
                 OR doc.text @@ s.keywords
             ORDER BY priority, rank DESC, congress DESC, b.id
             LIMIT 20
         )
         SELECT coalesce(jsonb_agg(jsonb_build_object('id', id, 'title', title, 'area', area)
             ORDER BY priority, rank DESC, congress DESC, id), '[]'::jsonb)
         FROM matches",
    )
    .bind(query)
    .fetch_one(&pool)
    .await
    .map(Json)
    .map_err(database_error)
}

#[derive(Deserialize)]
struct BillQuery {
    member: Option<String>,
}

async fn bill(
    State(pool): State<PgPool>,
    Path(id): Path<String>,
    Query(query): Query<BillQuery>,
) -> Response {
    sqlx::query_scalar(
        "SELECT jsonb_build_object(
             'id', b.id, 'title', b.title, 'area', b.area,
             'member_name', (SELECT name FROM members WHERE bioguide=$2 LIMIT 1),
             'summary', b.summary, 'subjects', b.subjects,
             'related', coalesce((
                 SELECT jsonb_agg(jsonb_build_object(
                     'id', n.id, 'title', n.title, 'area', n.area,
                     'score', bn.score, 'terms', bn.terms
                 ) ORDER BY bn.score DESC, n.id)
                 FROM bill_neighbors bn JOIN bill_records n ON n.id = bn.related_id
                 WHERE bn.bill_id = b.id
             ), '[]'::jsonb),
             'votes', coalesce((
                 SELECT jsonb_agg(jsonb_build_object(
                     'chamber', r.chamber, 'number', r.number, 'date', r.action_date,
                     'question', r.question, 'result', r.result, 'choice', c.choice
                 ) ORDER BY r.action_date DESC, r.chamber, r.number DESC)
                 FROM roll_bills rb JOIN rolls r USING (version_id)
                 LEFT JOIN members m ON m.bioguide = $2
                 LEFT JOIN cast_records c ON c.version_id = r.version_id
                     AND c.source_id = CASE WHEN r.chamber = 'house' THEN m.bioguide ELSE m.lis END
                 WHERE rb.bill_id = b.id
             ), '[]'::jsonb)
         ) FROM bill_records b WHERE b.id = $1",
    )
    .bind(&id)
    .bind(query.member)
    .fetch_optional(&pool)
    .await
    .map_err(database_error)?
    .map(|mut bill: Value| {
        if let Some(votes) = bill["votes"].as_array_mut() {
            for vote in votes {
                crate::spectrum::amendments::annotate(vote, &id);
            }
        }
        Json(bill)
    })
    .ok_or((StatusCode::NOT_FOUND, "bill not found"))
}

fn database_error(error: sqlx::Error) -> (StatusCode, &'static str) {
    eprintln!("Bill exploration query failed: {error}");
    (StatusCode::INTERNAL_SERVER_ERROR, "database query failed")
}
