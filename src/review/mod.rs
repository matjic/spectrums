mod batch;
mod stance;
mod topics;
pub use batch::run as automate;
mod auth;
mod context;
mod cues;
mod members;
mod procedure;
mod triage;

use anyhow::{Context, Result, ensure};
use axum::{
    Json, Router,
    extract::{DefaultBodyLimit, Path, State},
    http::{StatusCode, header},
    response::{Html, IntoResponse, Response},
    routing::get,
};
use serde::Deserialize;
use serde_json::{Value, json};
use sqlx::PgPool;

#[derive(Clone)]
struct Editor {
    pool: PgPool,
    reviewer: String,
}

pub fn routes(pool: PgPool, reviewer: String, token: String) -> Router {
    let api = Router::new()
        .route("/api/queue", get(queue))
        .route("/api/turn/{version}/{ordinal}", get(detail).post(decide))
        .layer(DefaultBodyLimit::max(16_384))
        .with_state(Editor { pool, reviewer });
    auth::protect(api,token)
        .route("/",get(||async {Html(include_str!("review.html"))}))
        .route("/review.mjs",get(||async { ([(header::CONTENT_TYPE,"text/javascript")],include_str!("review.mjs")) }))
        .layer(axum::middleware::map_response(|mut r:Response| async move {
            let h=r.headers_mut();
            h.insert(header::CACHE_CONTROL,"no-store".parse().unwrap());
            h.insert(header::REFERRER_POLICY,"no-referrer".parse().unwrap());
            h.insert(header::CONTENT_SECURITY_POLICY,"default-src 'none'; connect-src 'self'; style-src 'unsafe-inline'; script-src 'self'; frame-ancestors 'none'; base-uri 'none'; form-action 'none'".parse().unwrap());
            r
        }))
}

pub async fn serve(reviewer: &str) -> Result<()> {
    let reviewer = reviewer.trim();
    ensure!(
        !reviewer.starts_with("Spectrums AI/") && !reviewer.starts_with("Spectrums rules/"),
        "Reserved reviewer name"
    );
    ensure!(
        (1..=100).contains(&reviewer.chars().count()),
        "Provide a reviewer name"
    );
    let pool = sqlx::postgres::PgPoolOptions::new()
        .max_connections(5)
        .connect(&std::env::var("DATABASE_URL")?)
        .await?;
    sqlx::query("SELECT 1 FROM review_queue LIMIT 1")
        .execute(&pool)
        .await
        .context("run migrate before review")?;
    let listener = tokio::net::TcpListener::bind("127.0.0.1:3001").await?;
    let mut bytes = [0u8; 32];
    getrandom::getrandom(&mut bytes).map_err(|_| anyhow::anyhow!("cannot generate session key"))?;
    let token: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
    let link = std::env::current_dir()?.join("target").join("review.html");
    std::fs::create_dir_all(link.parent().unwrap())?;
    // Create a fresh private file rather than following a preexisting link.
    let mut options = std::fs::OpenOptions::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let tmp = link.with_extension(format!("{}.tmp", std::process::id()));
    let mut file = options.write(true).create_new(true).open(&tmp)?;
    use std::io::Write;
    writeln!(
        file,
        r#"<!doctype html><meta name="referrer" content="no-referrer"><title>Open Spectrums review</title><script>location.replace("http://127.0.0.1:3001/#{token}")</script>"#
    )?;
    std::fs::rename(tmp, &link)?;
    eprintln!(
        "Open {} to review as {reviewer}. Keep this session file private.",
        link.display()
    );
    axum::serve(listener, routes(pool, reviewer.into(), token)).await?;
    Ok(())
}

struct Problem(StatusCode, &'static str);
impl IntoResponse for Problem {
    fn into_response(self) -> Response {
        (self.0, self.1).into_response()
    }
}
fn internal(err: impl std::fmt::Display) -> Problem {
    eprintln!("Review query failed: {err}");
    Problem(
        StatusCode::INTERNAL_SERVER_ERROR,
        "Could not load or save the review.",
    )
}
impl From<sqlx::Error> for Problem {
    fn from(err: sqlx::Error) -> Self {
        internal(err)
    }
}
type Api = Result<Json<Value>, Problem>;
const STALE: Problem = Problem(
    StatusCode::CONFLICT,
    "The record changed. Reload the queue before deciding.",
);

async fn queue(State(editor): State<Editor>) -> Api {
    Ok(Json(Value::Array(
        triage::queue(&editor.pool, false).await.map_err(internal)?,
    )))
}

pub async fn report(pool: &PgPool) -> Result<()> {
    let rows = triage::queue(pool, true).await?;
    let totals: Vec<(String, i64)> =
        sqlx::query_as("SELECT status,count(*) FROM review_queue GROUP BY status ORDER BY status")
            .fetch_all(pool)
            .await?;
    for (status, count) in totals {
        println!("Floor turns {status}: {count}");
    }
    if rows.is_empty() {
        println!("No pending floor turns");
        return Ok(());
    }
    for (category, label) in [
        ("attention", "Needs review"),
        ("standard", "Routine remarks"),
        ("procedural", "Procedural"),
    ] {
        let count = rows
            .iter()
            .filter(|r| r["status"] == "pending" && r["triage"] == category)
            .count();
        println!("{label}: {count}");
    }
    Ok(())
}

#[derive(sqlx::FromRow)]
struct Turn {
    speaker: String,
    page: String,
    body: String,
    url: String,
    sha256: String,
    event_date: String,
    status: String,
    revision: i32,
}

async fn turn(pool: &PgPool, version: i64, ordinal: i32) -> Result<Turn, Problem> {
    sqlx::query_as("SELECT speaker,page,body,url,sha256,event_date,status,revision FROM review_queue WHERE version_id=$1 AND ordinal=$2")
      .bind(version).bind(ordinal).fetch_optional(pool).await?.ok_or(STALE)
}

async fn detail(State(editor): State<Editor>, Path((version, ordinal)): Path<(i64, i32)>) -> Api {
    let pool = &editor.pool;
    let t = turn(pool, version, ordinal).await?;
    let candidates = members::eligible(pool, &t.event_date, &t.speaker, &t.body)
        .await
        .map_err(internal)?;
    let (category, reasons) = triage::classify(&t.body, candidates.len());
    let suggestions = if t.url.ends_with("CREC-2024-04-12-pt1-PgH2328.htm") && candidates.len() == 1
    {
        stance::suggest(&t.body)
    } else {
        vec![]
    };
    let mut votes = serde_json::Map::new();
    for m in &candidates {
        votes.insert(
            m.id.clone(),
            context::votes(pool, &t.event_date, &m.id)
                .await
                .map_err(internal)?,
        );
    }
    let nearby: Value = sqlx::query_scalar(
        "SELECT coalesce(jsonb_agg(jsonb_build_object(
        'ordinal',ordinal,'speaker',speaker,'body',body,'page',page) ORDER BY ordinal),'[]'::jsonb)
        FROM floor_turns WHERE version_id=$1 AND ordinal IN ($2::integer-1,$2::integer+1)",
    )
    .bind(version)
    .bind(ordinal)
    .fetch_one(pool)
    .await?;
    let history: Value = sqlx::query_scalar(
        "SELECT coalesce(jsonb_agg(to_jsonb(d) ORDER BY revision DESC),'[]'::jsonb)
        FROM review_decisions d WHERE version_id=$1 AND ordinal=$2",
    )
    .bind(version)
    .bind(ordinal)
    .fetch_one(pool)
    .await?;
    Ok(Json(
        json!({"version":version,"ordinal":ordinal,"reviewer":editor.reviewer,"date":t.event_date,
        "page":t.page,"speaker":t.speaker,"body":t.body,"url":t.url,"hash":t.sha256,
        "status":t.status,"revision":t.revision,"triage":category,"reasons":reasons,
        "topics":topics::detect(&t.body),"suggestions":suggestions,"members":candidates,"votes":votes,"context":nearby,"history":history}),
    ))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Decision {
    revision: i32,
    status: String,
    member_id: Option<String>,
    summary: String,
    note: String,
    confirmed: bool,
}

async fn decide(
    State(editor): State<Editor>,
    Path((version, ordinal)): Path<(i64, i32)>,
    Json(d): Json<Decision>,
) -> Api {
    let pool = &editor.pool;
    let t = turn(pool, version, ordinal).await?;
    if d.revision != t.revision {
        return Err(STALE);
    }
    let summary = d.summary.trim();
    let note = d.note.trim();
    let invalid = |message| Problem(StatusCode::UNPROCESSABLE_ENTITY, message);
    if summary.chars().count() > 1500 || note.chars().count() > 1000 {
        return Err(invalid("Summary or note is too long."));
    }
    match d.status.as_str() {
        "approved" if !d.confirmed || d.member_id.is_none() || summary.is_empty() => {
            return Err(invalid(
                "Confirm the speaker and source and provide a paraphrase.",
            ));
        }
        "approved" => (),
        "withdrawn" if t.status != "approved" => {
            return Err(invalid("Only approved items can be withdrawn."));
        }
        "deferred" | "rejected" if t.status == "approved" => {
            return Err(invalid("Withdraw the published version first."));
        }
        "deferred" | "rejected" | "withdrawn" if !note.is_empty() => (),
        _ => return Err(invalid("Choose a valid decision and give a reason.")),
    }
    let member = if let Some(id) = &d.member_id {
        Some(
            members::eligible(pool, &t.event_date, &t.speaker, &t.body)
                .await
                .map_err(internal)?
                .into_iter()
                .find(|m| &m.id == id)
                .ok_or_else(|| invalid("That member does not match this speaker and term."))?,
        )
    } else {
        None
    };
    // Serialize against source replacement, curated publication and other reviewers.
    let mut tx = pool.begin().await?;
    sqlx::query("SELECT source_key FROM sources WHERE version_id=$1 OR source_key='section-702-statements' ORDER BY source_key FOR UPDATE")
        .bind(version).execute(&mut *tx).await?;
    let row:Option<i32>=sqlx::query_scalar("INSERT INTO review_decisions(version_id,ordinal,revision,reviewer,status,member_id,member_name,summary,note)
      SELECT version_id,ordinal,revision+1,$4,$5,$6,$7,$8,$9 FROM review_queue
      WHERE version_id=$1 AND ordinal=$2 AND revision=$3
      ON CONFLICT DO NOTHING RETURNING revision")
      .bind(version).bind(ordinal).bind(d.revision).bind(&editor.reviewer).bind(&d.status)
      .bind(&d.member_id).bind(member.map(|m|m.name)).bind(summary).bind(note).fetch_optional(&mut *tx).await?;
    let revision = row.ok_or(STALE)?;
    tx.commit().await?;
    Ok(Json(json!({"revision":revision,"status":d.status})))
}
