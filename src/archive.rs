use axum::{
    Json, Router,
    extract::{Path, Query, State},
    http::StatusCode,
    routing::get,
};
use percent_encoding::{NON_ALPHANUMERIC, utf8_percent_encode};
use serde_json::Value;
use sqlx::PgPool;

pub fn routes(pool: PgPool) -> Router {
    Router::new()
        .route(
            "/archive",
            get(|| async { crate::page(include_str!("archive.html"), true) }),
        )
        .route("/archive/coverage.json", get(coverage))
        .route("/archive/members.json", get(members))
        .route("/archive/records/{id}", get(records))
        .route("/archive/roles/{id}", get(roles))
        .route("/archive/bills/{id}", get(bill))
        .route("/archive/statements/{id}", get(statements))
        .with_state(pool)
}

type ArchiveResponse = Result<Json<Value>, (StatusCode, &'static str)>;

async fn coverage(State(pool): State<PgPool>) -> ArchiveResponse {
    sqlx::query_scalar(
        "WITH observed AS (
            SELECT chamber, 2001+(congress-107)*2+session-1 AS year,
                   array_agg(DISTINCT number) AS numbers, max(number) AS highest,
                   max(action_date) AS latest_vote,
                   array_agg(DISTINCT number ORDER BY number) FILTER (
                       WHERE NOT EXISTS (
                           SELECT FROM cast_records c WHERE c.version_id = r.version_id
                       )
                   ) AS no_choice_rolls
            FROM rolls r WHERE congress BETWEEN 107 AND $1 GROUP BY chamber,congress,session
        )
        SELECT coalesce(jsonb_agg(
            jsonb_build_object('chamber', chamber, 'year', year,
                'imported', coalesce(cardinality(o.numbers), 0), 'highest', o.highest,
                'latest_vote', o.latest_vote,
                'no_choice_rolls', coalesce(o.no_choice_rolls, ARRAY[]::int[]))
            || CASE WHEN i.checked_at IS NULL THEN '{}'::jsonb ELSE (
                SELECT jsonb_build_object(
                    'indexed', count(DISTINCT number),
                    'missing', count(DISTINCT number) FILTER (WHERE is_missing),
                    'missing_rolls', coalesce(
                        array_agg(DISTINCT number ORDER BY number) FILTER (WHERE is_missing),
                        ARRAY[]::int[]
                    ),
                    'checked_at', i.checked_at, 'index_source', i.origin
                )
                FROM unnest(i.numbers) AS indexed(number)
                CROSS JOIN LATERAL (
                    SELECT NOT coalesce(number = ANY(o.numbers), false) AS is_missing
                ) gap
            ) END ORDER BY year,chamber
        ), '[]'::jsonb)
        FROM observed o
        FULL JOIN (SELECT * FROM coverage_indexes WHERE year BETWEEN 2001 AND $2) i
        USING (chamber,year)",
    )
    .bind(crate::ingest::LAST_CONGRESS)
    .bind(crate::ingest::LAST_SESSION_YEAR)
    .fetch_one(&pool)
    .await
    .map(Json)
    .map_err(database_error)
}

async fn members(State(pool): State<PgPool>) -> ArchiveResponse {
    sqlx::query_scalar(
        "SELECT COALESCE(jsonb_agg(
             jsonb_build_object('bioguide', m.bioguide, 'name', m.name, 'terms', t.terms)
             ORDER BY m.name, m.bioguide
         ), '[]'::jsonb)
         FROM members m
         CROSS JOIN LATERAL (
             SELECT COALESCE(jsonb_agg(
                 jsonb_build_object(
                     'chamber', chamber, 'state', state, 'district', district,
                     'party', party, 'start_date', start_date, 'end_date', end_date
                 ) ORDER BY start_date, chamber
             ), '[]'::jsonb) AS terms
             FROM term_records
             WHERE version_id = m.version_id AND bioguide = m.bioguide
         ) t",
    )
    .fetch_one(&pool)
    .await
    .map(Json)
    .map_err(database_error)
}

#[derive(serde::Deserialize)]
struct RecordsQuery {
    year: Option<i32>,
}

async fn records(
    State(pool): State<PgPool>,
    Path(id): Path<String>,
    Query(query): Query<RecordsQuery>,
) -> ArchiveResponse {
    if query.year.is_some_and(|year| !(1..9999).contains(&year)) {
        return Err((StatusCode::BAD_REQUEST, "Invalid record year"));
    }
    sqlx::query_scalar(
        "SELECT COALESCE(jsonb_agg(
             jsonb_build_object(
                 'chamber', r.chamber, 'congress', r.congress, 'session', r.session,
                 'number', r.number, 'action_date', r.action_date, 'question', r.question,
                 'description', r.description, 'result', r.result, 'measure', r.measure, 'amendment', r.amendment,
                 'bill', CASE WHEN rb.bill_id IS NOT NULL THEN jsonb_build_object(
                     'id', rb.bill_id, 'title', b.title, 'area', b.area, 'subjects', b.subjects
                 ) END,
                 'choice', c.choice, 'party', c.party, 'state', c.state,
                 'correction_url', CASE WHEN r.chamber='house' AND r.congress=108 AND r.session=1 AND r.number=2
                    AND c.bioguide='B001247' AND c.choice='Hastert' AND (v.locator='https://clerk.house.gov/evs/2003/roll002.xml' OR v.locator LIKE 'https://regs.datadawn.org/openregs/member_votes?%')
                    THEN 'https://www.govinfo.gov/content/pkg/CREC-2003-01-07/pdf/CREC-2003-01-07-pt1-PgH2-2.pdf#page=2' END,
                 'archive_url', CASE WHEN v.locator LIKE 'https://regs.datadawn.org/openregs/member_votes?%' THEN v.locator END,
                 'source_url', CASE
                     WHEN v.locator LIKE 'https://regs.datadawn.org/openregs/member_votes?%' THEN
                       CASE WHEN r.chamber='house' THEN
                         'https://clerk.house.gov/evs/' || (1787+2*r.congress+r.session-1) || '/roll' || lpad(r.number::text, greatest(length(r.number::text),3), '0') || '.xml'
                       ELSE 'https://www.senate.gov/legislative/LIS/roll_call_votes/vote' || r.congress || r.session ||
                          '/vote_' || r.congress || '_' || r.session || '_' || lpad(r.number::text,5,'0') || '.xml' END
                     WHEN r.chamber = 'house' AND v.locator LIKE 'https://clerk.house.gov/evs/%'
                       OR r.chamber = 'senate' AND v.locator LIKE 'https://www.senate.gov/legislative/LIS/roll_call_votes/%'
                     THEN v.locator
                 END
             ) ORDER BY r.action_date DESC NULLS LAST, r.congress DESC, r.session DESC,
                        r.number DESC, r.chamber
         ), '[]'::jsonb)
         FROM casts c
         JOIN roll_records r USING (version_id)
         JOIN source_versions v ON v.id = r.version_id
         LEFT JOIN roll_bills rb ON rb.version_id = r.version_id
         LEFT JOIN bill_records b ON b.id = rb.bill_id
         WHERE c.bioguide = $1 AND ($2::int IS NULL OR
             r.action_date >= make_date($2, 1, 1) AND r.action_date < make_date($2 + 1, 1, 1))",
    )
    .bind(id)
    .bind(query.year)
    .fetch_one(&pool)
    .await
    .map(|mut records:Value| {
        if let Some(rows)=records.as_array_mut(){
            for row in rows {
                if row["chamber"] == "house" {
                    if let Some(id) = row["bill"]["id"].as_str() {
                        crate::spectrum::amendments::annotate(row, &id.to_owned());
                    }
                    continue;
                }
                if row["chamber"] != "senate" { continue; }
                let field=|key:&str| row[key].as_i64().and_then(|v|i32::try_from(v).ok());
                if let (Some(c),Some(s),Some(n))=(field("congress"),field("session"),field("number"))
                    && let Some(vp)=crate::tiebreakers::lookup(c,s,n){
                    row["vp"]=Value::String(vp.label());
                }
            }
        }
        Json(records)
    })
    .map_err(database_error)
}

async fn bill(State(pool): State<PgPool>, Path(id): Path<String>) -> ArchiveResponse {
    sqlx::query_scalar(
        "SELECT jsonb_build_object(
             'summary', summary, 'locator', locator, 'checked_at', checked_at
         )
         FROM bill_records WHERE id = $1",
    )
    .bind(id)
    .fetch_optional(&pool)
    .await
    .map_err(database_error)?
    .map(Json)
    .ok_or((StatusCode::NOT_FOUND, "Bill metadata unavailable"))
}

fn database_error(error: sqlx::Error) -> (StatusCode, &'static str) {
    eprintln!("Archive query failed: {error}");
    (StatusCode::INTERNAL_SERVER_ERROR, "Archive query failed")
}

async fn statements(State(pool): State<PgPool>, Path(id): Path<String>) -> ArchiveResponse {
    let rows: Vec<(Value, Option<String>)> = sqlx::query_as(
        "WITH public_statements AS (
             SELECT event_id,event_date,kind,speaker,summary,locator,url,source_version,
                    NULL::integer AS revision, NULL::text AS anchor,
                    turn_ordinal, NULL::text AS origin
             FROM statements WHERE member_id=$1
             UNION ALL
             SELECT e.event_id,e.event_date,e.kind,e.speaker,
                    CASE WHEN r.reviewer LIKE 'Spectrums rules/%'
                         THEN 'Floor remarks in the Congressional Record.'
                         ELSE e.summary END,
                    e.locator,e.url,e.source_version,e.revision,
                    CASE WHEN r.reviewer LIKE 'Spectrums rules/%' THEN NULL ELSE left(t.body, 101) END,
                    t.ordinal,
                    CASE WHEN r.reviewer LIKE 'Spectrums AI/%' THEN 'ai_review'
                         WHEN r.reviewer LIKE 'Spectrums rules/%' THEN 'source_index'
                         ELSE 'editor_review' END
             FROM editorial_statements e
             JOIN floor_turns t ON t.version_id=e.source_version
                 AND e.event_id='review-' || t.version_id || '-' || t.ordinal
             JOIN latest_reviews r ON r.version_id=t.version_id
                 AND r.ordinal=t.ordinal AND r.revision=e.revision
             WHERE e.member_id=$1
         )
         SELECT jsonb_build_object(
             'event_id',event_id,'date',event_date,'kind',kind,'speaker',speaker,
             'summary',summary,'locator',s.locator,'url',url,
             'source_sha256',v.sha256,'captured_at',v.captured_at
         ) || CASE WHEN revision IS NULL THEN '{}'::jsonb
                   ELSE jsonb_build_object('revision',revision,'origin',origin) END,
         anchor
         FROM public_statements s JOIN source_versions v ON v.id=s.source_version
         ORDER BY event_date DESC,turn_ordinal DESC NULLS LAST,event_id",
    )
    .bind(id)
    .fetch_all(&pool)
    .await
    .map_err(database_error)?;

    let statements = rows
        .into_iter()
        .map(|(mut statement, anchor)| {
            if let Some(anchor) = anchor.as_deref().and_then(passage_anchor)
                && let Some(url) = statement["url"].as_str()
                && !url.contains('#')
            {
                statement["url"] = Value::String(format!(
                    "{url}#:~:text={}",
                    utf8_percent_encode(anchor, NON_ALPHANUMERIC)
                ));
            }
            statement
        })
        .collect();
    Ok(Json(Value::Array(statements)))
}

fn passage_anchor(opening: &str) -> Option<&str> {
    let anchor = if opening.chars().count() == 101 {
        opening.rsplit_once(char::is_whitespace)?.0
    } else {
        opening
    }
    .trim();
    (anchor.chars().count() >= 25).then_some(anchor)
}

async fn roles(State(pool): State<PgPool>, Path(id): Path<String>) -> ArchiveResponse {
    sqlx::query_scalar(
        "SELECT jsonb_build_object(
        'leadership',coalesce((SELECT jsonb_agg(to_jsonb(l) ORDER BY start_date DESC,title)
          FROM leadership_roles l WHERE bioguide=$1),'[]'),
        'committees',coalesce((SELECT jsonb_agg(to_jsonb(c)-'version_id' ORDER BY congress DESC,name)
          FROM committee_assignments c WHERE bioguide=$1),'[]'))")
    .bind(id).fetch_one(&pool).await.map(Json).map_err(database_error)
}
