use crate::spectrum::{self, Chamber, ChamberQuery};
use axum::{
    Json, Router,
    extract::{Path, Query, State},
    http::StatusCode,
    routing::get,
};
use serde::{Deserialize, Serialize};
use sqlx::PgPool;

pub fn routes(pool: PgPool) -> Router {
    Router::new()
        .route("/archive/groups/{congress}", get(groups))
        .with_state(pool)
}

#[derive(Serialize, sqlx::FromRow)]
struct Assignment {
    bioguide: String,
    name: String,
    url: String,
    snapshot: Option<String>,
}

#[derive(Deserialize, Serialize)]
struct Caucus {
    congress: i32,
    bioguide: String,
    name: String,
    url: String,
}

#[derive(Serialize)]
struct Groups {
    committees: Vec<Assignment>,
    leadership: Vec<Assignment>,
    caucuses: Vec<Caucus>,
}

async fn load(pool: &PgPool, congress: i32, chamber: Chamber) -> anyhow::Result<Groups> {
    let start_year = 1789 + (congress - 1) * 2;
    let committees = sqlx::query_as(
        "SELECT bioguide,name,url,snapshot::text AS snapshot
         FROM committee_assignments WHERE congress=$1 AND chamber IN ($2,'joint')
         ORDER BY name,bioguide,url,snapshot",
    )
    .bind(congress)
    .bind(chamber.as_str())
    .fetch_all(pool)
    .await?;
    let leadership = sqlx::query_as(
        "SELECT DISTINCT bioguide,title AS name,url,NULL::text AS snapshot
         FROM leadership_roles
         WHERE chamber=$2 AND start_date < make_date($1+2,1,3)
         AND COALESCE(end_date,start_date+1) > make_date($1,1,3)
         ORDER BY name,bioguide,url",
    )
    .bind(start_year)
    .bind(chamber.as_str())
    .fetch_all(pool)
    .await?;
    let mut caucuses = vec![];
    if matches!(chamber, Chamber::House) {
        for source in [
            include_bytes!("../data/caucuses.csv").as_slice(),
            include_bytes!("../data/caucuses119.csv").as_slice(),
        ] {
            for row in csv::Reader::from_reader(source).deserialize::<Caucus>() {
                let caucus = row?;
                if caucus.congress == congress {
                    caucuses.push(caucus);
                }
            }
        }
    }
    Ok(Groups {
        committees,
        leadership,
        caucuses,
    })
}

async fn groups(
    State(pool): State<PgPool>,
    Path(congress): Path<i32>,
    Query(ChamberQuery { chamber }): Query<ChamberQuery>,
) -> Result<Json<Groups>, StatusCode> {
    if !(spectrum::FIRST..=spectrum::LAST).contains(&congress) {
        return Err(StatusCode::NOT_FOUND);
    }
    load(&pool, congress, chamber)
        .await
        .map(Json)
        .map_err(|error| {
            eprintln!("Groups for Congress {congress}: {error:#}");
            StatusCode::INTERNAL_SERVER_ERROR
        })
}
