mod alignment;
mod analysis;
mod archive;
mod evidence;
mod export;
mod groups;
mod history;
#[cfg(test)]
mod http_tests;
mod idea_routes;
mod ideas;
mod ingest;
mod neighbors;
mod party_trends;
mod review;
mod spectrum;
mod tiebreakers;
mod votes;

use axum::{Json, Router, http::header, response::Html, routing::get};
use serde::Serialize;
use std::{
    env,
    error::Error,
    io::{self, Write},
};

#[derive(Serialize)]
struct Case {
    votes: Vec<votes::Vote>,
    evidence: Vec<evidence::Evidence>,
}

impl Case {
    fn load() -> Result<Self, String> {
        let votes = votes::load()?;
        let evidence = evidence::load(&votes)?;
        Ok(Self { votes, evidence })
    }
}

fn download(bytes: Vec<u8>, disposition: &'static str) -> axum::routing::MethodRouter {
    get(move || async move {
        (
            [
                (header::CONTENT_TYPE, "text/csv; charset=utf-8"),
                (header::CONTENT_DISPOSITION, disposition),
            ],
            bytes,
        )
    })
}

fn javascript(source: &'static str) -> axum::routing::MethodRouter {
    get(move || async move {
        (
            [(header::CONTENT_TYPE, "text/javascript; charset=utf-8")],
            source,
        )
    })
}

// Keep contextual links (including their JS hooks) inside the shared header.
fn page(template: &str, archive: bool) -> Html<String> {
    let (before, rest) = template.split_once("<!--nav-->").unwrap();
    let (context, after) = rest.split_once("<!--/nav-->").unwrap();
    let nav = include_str!("navigation.html").replace("<!--context-->", context);
    let mut html = format!("{before}{nav}{after}");
    if !archive {
        while let Some(start) = html.find("<!--archive-->") {
            let end = html[start..].find("<!--/archive-->").unwrap();
            html.replace_range(start..start + end + "<!--/archive-->".len(), "");
        }
    }
    Html(html)
}

fn app(case: Case, archive: bool) -> Result<Router, csv::Error> {
    let votes = export::votes(&case.votes)?;
    let evidence = export::evidence(&case.evidence)?;
    let case = std::sync::Arc::new(case);
    Ok(Router::new()
        .route(
            "/style.css",
            get(|| async {
                (
                    [(header::CONTENT_TYPE, "text/css")],
                    include_str!("style.css"),
                )
            }),
        )
        .route("/app.mjs", javascript(include_str!("app.mjs")))
        .route("/records.mjs", javascript(include_str!("records.mjs")))
        .route("/case.json", get(move || async move { Json(case) }))
        .route(
            "/",
            get(move || async move { page(include_str!("index.html"), archive) }),
        )
        .route(
            "/section-702",
            get(move || async move { page(include_str!("section702.html"), archive) }),
        )
        .route(
            "/votes.csv",
            download(votes, "attachment; filename=votes.csv"),
        )
        .route(
            "/evidence.csv",
            download(evidence, "attachment; filename=evidence.csv"),
        ))
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn Error>> {
    let arguments: Vec<_> = env::args().skip(1).collect();
    if let [command, reviewer] = arguments.as_slice()
        && command == "review"
    {
        review::serve(reviewer).await?;
        return Ok(());
    }
    if matches!(
        arguments.first().map(String::as_str),
        Some(
            "import-bulk"
                | "sync-votes"
                | "sync-bills"
                | "fill-gaps"
                | "auto-review"
                | "migrate"
                | "status"
                | "ingest"
                | "backfill"
                | "import"
        )
    ) {
        ingest::run(&arguments).await?;
        return Ok(());
    }
    if let [command, dir] = arguments.as_slice()
        && command == "import-voteview"
    {
        let pool = sqlx::PgPool::connect(&env::var("DATABASE_URL")?).await?;
        spectrum::import(&pool, std::path::Path::new(dir)).await?;
        return Ok(());
    }
    if arguments == ["realign-voteview"] {
        let pool = sqlx::PgPool::connect(&env::var("DATABASE_URL")?).await?;
        spectrum::realign(&pool).await?;
        return Ok(());
    }
    if arguments == ["spectrum-trends"] {
        let pool = sqlx::postgres::PgPoolOptions::new()
            .max_connections(3)
            .connect(&env::var("DATABASE_URL")?)
            .await?;
        let report = spectrum::trends(&pool).await?;
        serde_json::to_writer_pretty(io::stdout().lock(), &report)?;
        println!();
        return Ok(());
    }
    let mut args = env::args().skip(1);
    match (args.next().as_deref(), args.next().as_deref(), args.next()) {
        (None | Some("serve" | "serve-db"), None, None) => {
            let enabled = arguments.first().is_some_and(|s| s == "serve-db");
            let mut router = app(Case::load()?, enabled)?;
            if enabled {
                let pool = sqlx::postgres::PgPoolOptions::new().max_connections(5).connect(&env::var("DATABASE_URL")?).await?;
                sqlx::query("SELECT 1 FROM statements LIMIT 1").execute(&pool).await?;
                router = router.merge(groups::routes(pool.clone())).merge(idea_routes::routes(pool.clone())).merge(spectrum::routes(pool.clone())).merge(analysis::routes(pool.clone())).merge(archive::routes(pool))
                    .route("/majority.mjs", javascript(include_str!("majority.mjs")))
                    .route("/history.mjs", javascript(include_str!("history.mjs")))
                    .route("/topics.mjs", javascript(include_str!("topics.mjs")))
                    .route("/groups.mjs", javascript(include_str!("groups.mjs")))
                    .route("/neighbors.mjs", javascript(include_str!("neighbors.mjs")))
                    .route("/roles.mjs", javascript(include_str!("roles.mjs")))
                    .route("/roles.css",get(||async { ([(header::CONTENT_TYPE,"text/css")],include_str!("roles.css")) }))
                    .route("/analysis.mjs", javascript(include_str!("analysis.mjs")))
                    .route("/analysis.css",get(||async { ([(header::CONTENT_TYPE,"text/css")],include_str!("analysis.css")) }));
            }
            router = router.route("/features.json", get(move || async move { Json(serde_json::json!({"archive":enabled})) }));
            let listener = tokio::net::TcpListener::bind("127.0.0.1:3000").await?;
            eprintln!("Spectrums at http://{}", listener.local_addr()?);
            axum::serve(listener, router).await?;
        }
        (Some("export"), Some(kind @ ("votes" | "evidence")), None) => {
            let case = Case::load()?;
            let bytes = match kind {
                "votes" => export::votes(&case.votes)?,
                _ => export::evidence(&case.evidence)?,
            };
            io::stdout().lock().write_all(&bytes)?;
        }
        _ => return Err("Usage: spectrums [serve | serve-db | import-voteview DIR | realign-voteview | spectrum-trends | review REVIEWER | migrate | auto-review | status | sync-votes | fill-gaps | ingest | backfill | import-bulk | import | export votes | export evidence]".into()),
    }
    Ok(())
}
