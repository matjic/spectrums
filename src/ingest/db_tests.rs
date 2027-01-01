use super::{Cast, members, senate, store};
use anyhow::{Context, Result, ensure};
use axum::{
    Router,
    body::{Body, to_bytes},
    http::{Method, Request, StatusCode},
};
use serde_json::{Value, json};
use sqlx::{PgPool, postgres::PgPoolOptions};
use std::time::{SystemTime, UNIX_EPOCH};
use tower::ServiceExt;

#[tokio::test]
#[ignore = "requires TEST_DATABASE_URL and permission to create a PostgreSQL schema"]
async fn stores_roll_versions_and_resolves_casts() -> Result<()> {
    let url = std::env::var("TEST_DATABASE_URL").context("set TEST_DATABASE_URL")?;
    let schema = format!(
        "ingest_test_{}_{}",
        std::process::id(),
        SystemTime::now().duration_since(UNIX_EPOCH)?.as_nanos()
    );
    let pool = PgPoolOptions::new()
        .max_connections(1)
        .connect(&url)
        .await?;
    sqlx::query(&format!("CREATE SCHEMA {schema}"))
        .execute(&pool)
        .await?;

    let result = check_storage(&pool, &schema).await;
    let cleanup = sqlx::query(&format!("DROP SCHEMA {schema} CASCADE"))
        .execute(&pool)
        .await;
    pool.close().await;
    result?;
    cleanup.context("drop the test schema")?;
    Ok(())
}

async fn check_storage(pool: &PgPool, schema: &str) -> Result<()> {
    sqlx::query(&format!("SET search_path TO {schema}"))
        .execute(pool)
        .await?;
    sqlx::migrate!().run(pool).await?;
    let locator = "https://example.test/senate.xml";
    let fixture = include_str!("../../tests/fixtures/senate.xml");
    let fixture = fixture.replace("S001", "S123");
    let original = senate::parse(fixture.as_bytes(), 2024, 154)?;
    ensure!(store::roll(pool, &original, locator, fixture.as_bytes()).await?);

    let before_bulk = current_cast(pool).await?;
    ensure!(
        !store::roll(
            pool,
            &original,
            "https://regs.datadawn.org/openregs/member_votes?congress=118",
            b"secondary source"
        )
        .await?
    );
    ensure!(current_cast(pool).await? == before_bulk);
    let missing = super::gaps(pool, 9999).await?;
    ensure!(
        missing.len() == 153 && missing[0] == ("senate".into(), 2024, 1) && missing[152].2 == 153
    );
    ensure!(super::gaps(pool, 2).await? == missing[..2]);
    let (first_version, choice, member) = current_cast(pool).await?;
    ensure!(
        choice == "Yea" && member.is_none(),
        "unexpected initial cast"
    );

    ensure!(!store::roll(pool, &original, locator, fixture.as_bytes()).await?);
    ensure!(current_cast(pool).await?.0 == first_version);

    let changed_fixture = fixture
        .replace(
            "<yeas>1</yeas><nays>0</nays>",
            "<yeas>0</yeas><nays>1</nays>",
        )
        .replace("<vote_cast>Yea</vote_cast>", "<vote_cast>Nay</vote_cast>");
    let changed = senate::parse(changed_fixture.as_bytes(), 2024, 154)?;
    ensure!(store::roll(pool, &changed, locator, changed_fixture.as_bytes()).await?);
    let (second_version, choice, _) = current_cast(pool).await?;
    ensure!(second_version != first_version && choice == "Nay");

    ensure!(!store::roll(pool, &original, locator, fixture.as_bytes()).await?);
    ensure!(current_cast(pool).await? == (first_version, "Yea".to_owned(), None));

    let mut invalid = changed;
    let cast = &invalid.casts[0];
    invalid.casts.push(Cast {
        source_id: cast.source_id.clone(),
        name: cast.name.clone(),
        party: cast.party.clone(),
        state: cast.state.clone(),
        choice: cast.choice.clone(),
    });
    let error = store::roll(pool, &invalid, locator, b"invalid duplicate cast")
        .await
        .expect_err("duplicate cast should violate the primary key");
    ensure!(
        error
            .downcast_ref::<sqlx::Error>()
            .and_then(sqlx::Error::as_database_error)
            .and_then(|db_error| db_error.constraint())
            == Some("cast_records_pkey"),
        "unexpected duplicate cast error: {error}"
    );
    ensure!(current_cast(pool).await? == (first_version, "Yea".to_owned(), None));
    let counts: (i64, i64, i64) = sqlx::query_as(
        "SELECT (SELECT count(*) FROM source_versions),
                (SELECT count(*) FROM roll_records),
                (SELECT count(*) FROM cast_records)",
    )
    .fetch_one(pool)
    .await?;
    ensure!(counts == (2, 2, 2), "unexpected history counts: {counts:?}");

    let roster = include_bytes!("../../tests/fixtures/members.json");
    store::members(
        pool,
        &[store::Roster {
            key: "members-current",
            url: "https://example.test/members.json".into(),
            bytes: roster.to_vec(),
            people: members::parse(roster)?,
        }],
    )
    .await?;
    ensure!(
        current_cast(pool).await? == (first_version, "Yea".to_owned(), Some("X000002".to_owned()))
    );
    let terms: i64 = sqlx::query_scalar("SELECT count(*) FROM member_terms")
        .fetch_one(pool)
        .await?;
    ensure!(terms == 2, "unexpected number of member terms: {terms}");
    // The archive exposes selected statements only, never the private turn body.
    let mut tx = pool.begin().await?;
    let source = store::capture(&mut tx, "floor-test", "https://example.test/floor", b"raw")
        .await?
        .unwrap();
    let publication = store::capture(&mut tx, "publication-test", "embedded:test", b"manifest")
        .await?
        .unwrap();
    sqlx::query("INSERT INTO floor_turns VALUES ($1,1,'H123','EXAMPLE','private text')")
        .bind(source)
        .execute(&mut *tx)
        .await?;
    sqlx::query("INSERT INTO statement_records VALUES ($1,'event-test',$2,1,'2024-01-04','Floor remarks','X000001','Alex Q. Example','Selected summary','H123','https://example.test/floor')")
      .bind(publication).bind(source).execute(&mut *tx).await?;
    tx.commit().await?;
    let api = crate::archive::routes(pool.clone());
    for (path, expected) in [
        ("/archive/members.json", 2),
        ("/archive/coverage.json", 1),
        ("/archive/records/X000002", 1),
        ("/archive/records/X000002?year=2024", 1),
        ("/archive/records/X000002?year=2023", 0),
        ("/archive/records/X000001", 0),
        ("/archive/statements/X000001", 1),
        ("/archive/statements/X000002", 0),
    ] {
        let response = api
            .clone()
            .oneshot(Request::get(path).body(Body::empty())?)
            .await?;
        ensure!(
            response.status().is_success(),
            "failed archive route {path}"
        );
        let data: serde_json::Value =
            serde_json::from_slice(&to_bytes(response.into_body(), 65536).await?)?;
        ensure!(
            data.as_array().context("expected an archive array")?.len() == expected,
            "unexpected archive rows at {path}"
        );
        if path == "/archive/coverage.json" {
            ensure!(
                data[0]
                    == json!({
                        "chamber":"senate", "year":2024, "imported":1, "highest":154,
                        "latest_vote":"2024-05-23", "no_choice_rolls":[]
                    })
            );
        } else if path == "/archive/statements/X000001" {
            ensure!(
                data[0]["summary"] == "Selected summary"
                    && data[0]["locator"] == "H123"
                    && !data.to_string().contains("private text")
            );
        } else if expected == 1 {
            ensure!(
                data[0]["description"] == "A motion"
                    && data[0]["choice"] == "Yea"
                    && data[0]["source_url"].is_null(),
                "incorrect vote or private locator exposed"
            );
        }
    }
    let pending = super::sync::record_index(pool, "senate", 2024, &[1, 3, 154]).await?;
    ensure!(pending == [1, 3]);
    ensure!(
        super::sync::record_index(pool, "senate", 2024, &[1, 154])
            .await
            .is_err()
    );
    let mut no_choices = senate::parse(fixture.as_bytes(), 2024, 154)?;
    no_choices.number = 3;
    no_choices.casts.clear();
    store::roll(pool, &no_choices, locator, b"no recorded choices").await?;
    super::sync::record_index(pool, "house", 2001, &[1, 2]).await?;
    let response = api
        .clone()
        .oneshot(Request::get("/archive/coverage.json").body(Body::empty())?)
        .await?;
    let rows: Value = serde_json::from_slice(&to_bytes(response.into_body(), 65536).await?)?;
    ensure!(
        rows[0]["imported"] == 0
            && rows[0]["missing"] == 2
            && rows[0]["missing_rolls"] == json!([1, 2])
            && rows[0]["latest_vote"].is_null()
            && rows[1]["indexed"] == 3
            && rows[1]["imported"] == 2
            && rows[1]["missing"] == 1
            && rows[1]["missing_rolls"] == json!([1])
            && rows[1]["no_choice_rolls"] == json!([3])
    );
    let rows = super::sync::coverage(pool, Some("senate")).await?;
    ensure!(rows.len() == 1 && rows[0].missing == 1);
    sqlx::query("INSERT INTO bulk_indexes VALUES ('house',2001,ARRAY[1,2,3],$1),('house',2002,ARRAY[1,2,3],$1)").bind(first_version).execute(pool).await?;
    let historical = super::sync::coverage(pool, Some("house")).await?;
    ensure!(historical.len() == 2 && historical[0].missing == 2 && historical[1].missing == 3);
    check_review(pool, &api).await?;
    check_analysis(pool).await?;
    check_rollover(pool).await?;
    check_tallies(pool).await
}

async fn check_rollover(pool: &PgPool) -> Result<()> {
    let xml = include_str!("../../tests/fixtures/senate.xml")
        .replace(">118<", ">120<")
        .replace("<session>2", "<session>1")
        .replace("2024", "2027")
        .replace("May 23", "January 3")
        .replace(">154<", ">1<");
    let first = senate::parse(xml.as_bytes(), 2027, 1)?;
    ensure!(first.congress == 120 && first.session == 1);
    let url = super::fetch::roll_url("senate", 2027, 1);
    ensure!(store::roll(pool, &first, &url, xml.as_bytes()).await?);
    ensure!(
        super::sync::record_index(pool, "senate", 2027, &[1])
            .await?
            .is_empty()
    );
    ensure!(super::sync::record_source_index(pool, "senate", 2028, &[1], "DataDawn").await? == [1]);
    ensure!(
        super::sync::record_index(pool, "senate", 2029, &[1])
            .await
            .is_err()
    );

    let response = crate::archive::routes(pool.clone())
        .oneshot(Request::get("/archive/coverage.json").body(Body::empty())?)
        .await?;
    ensure!(response.status() == StatusCode::OK);
    let rows: Vec<Value> = serde_json::from_slice(&to_bytes(response.into_body(), 65536).await?)?;
    for (year, imported) in [(2027, 1), (2028, 0)] {
        let row = rows
            .iter()
            .find(|row| row["year"] == year && row["chamber"] == "senate")
            .with_context(|| format!("no Senate coverage for {year}"))?;
        ensure!(row["index_source"] == if year == 2028 { "DataDawn" } else { "official" });
        ensure!(
            row["indexed"] == 1 && row["imported"] == imported && row["missing"] == 1 - imported
        );
    }

    ensure!(super::sync::record_index(pool, "senate", 2028, &[1, 2]).await? == [1, 2]);
    ensure!(
        super::sync::record_source_index(pool, "senate", 2028, &[1], "DataDawn")
            .await
            .is_err()
    );
    let origin: String = sqlx::query_scalar(
        "SELECT origin FROM coverage_indexes WHERE chamber='senate' AND year=2028",
    )
    .fetch_one(pool)
    .await?;
    ensure!(origin == "official");

    // Storing a roll creates its bill link before metadata is available.
    let (_, ids) = super::bills::pending_bills(pool, 2027).await?;
    ensure!(ids == ["120-hr-1"]);
    sqlx::query(
        "INSERT INTO bill_records(id,title,subjects,locator,sha256)
                 VALUES ('120-hr-1','First bill','{}','example','a')",
    )
    .execute(pool)
    .await?;
    ensure!(super::bills::pending_bills(pool, 2027).await?.1.is_empty());
    let next_xml = xml.replace(">1</vote_number>", ">3</vote_number>");
    let next = senate::parse(next_xml.as_bytes(), 2027, 3)?;
    let url = super::fetch::roll_url("senate", 2027, 3);
    ensure!(store::roll(pool, &next, &url, next_xml.as_bytes()).await?);
    ensure!(super::bills::pending_bills(pool, 2027).await?.1 == ["120-hr-1"]);
    ensure!(
        super::gaps(pool, 9999)
            .await?
            .contains(&("senate".to_owned(), 2027, 2))
    );
    Ok(())
}

async fn check_review(pool: &PgPool, archive: &Router) -> Result<()> {
    let url =
        "https://www.govinfo.gov/content/pkg/CREC-2024-01-04/html/CREC-2024-01-04-pt1-PgH123.htm";
    let turn = "Mr. EXAMPLE. Test floor remarks here.";
    let mut tx = pool.begin().await?;
    let version = store::capture(&mut tx, "floor-review-test", url, turn.as_bytes())
        .await?
        .context("capture review fixture")?;
    sqlx::query("INSERT INTO floor_turns VALUES ($1,1,'H123','EXAMPLE',$2)")
        .bind(version)
        .bind(turn)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;

    let review = crate::review::routes(pool.clone(), "editor".into(), "test-secret".into());
    let path = format!("/api/turn/{version}/1");
    let queue = review_request(&review, Method::GET, "/api/queue", None, StatusCode::OK).await?;
    ensure!(
        queue
            .as_array()
            .context("expected review queue array")?
            .len()
            == 1
    );
    ensure!(queue[0]["status"] == "pending" && queue[0]["revision"] == 0);
    let detail = review_request(&review, Method::GET, &path, None, StatusCode::OK).await?;
    ensure!(
        detail["history"]
            .as_array()
            .context("expected review history")?
            .is_empty()
    );
    ensure!(detail.to_string().contains(turn));
    ensure!(queue[0]["triage"] == "standard" && detail["triage"] == queue[0]["triage"]);
    ensure!(detail["reasons"] == queue[0]["reasons"]);
    ensure!(detail["history"].as_array().unwrap().is_empty());
    check_public_review(archive, turn, None).await?;

    let mut approval = json!({
        "revision": 0, "status": "approved", "member_id": "X999999",
        "summary": "Reviewed floor summary", "note": "Private review note", "confirmed": true,
    });
    review_request(
        &review,
        Method::POST,
        &path,
        Some(approval.clone()),
        StatusCode::UNPROCESSABLE_ENTITY,
    )
    .await?;
    approval["member_id"] = json!("X000001");
    approval.as_object_mut().unwrap().remove("confirmed");
    review_request(
        &review,
        Method::POST,
        &path,
        Some(approval.clone()),
        StatusCode::UNPROCESSABLE_ENTITY,
    )
    .await?;
    approval["confirmed"] = json!(true);
    check_public_review(archive, turn, None).await?;

    for (revision, status, summary) in [
        (0, "deferred", None),
        (1, "rejected", None),
        (2, "approved", Some("Reviewed floor summary")),
        (3, "approved", Some("Edited floor summary")),
        (4, "withdrawn", None),
    ] {
        let decision = json!({
            "revision": revision, "status": status,
            "member_id": summary.map(|_| "X000001"), "summary": summary.unwrap_or(""),
            "note": "Private review note", "confirmed": true,
        });
        review_request(&review, Method::POST, &path, Some(decision), StatusCode::OK).await?;
        let detail = review_request(&review, Method::GET, &path, None, StatusCode::OK).await?;
        let history = detail["history"]
            .as_array()
            .context("expected review history")?;
        ensure!(history.len() == revision + 1);
        let queue =
            review_request(&review, Method::GET, "/api/queue", None, StatusCode::OK).await?;
        ensure!(queue[0]["status"] == status && queue[0]["triage"] == "standard");
        ensure!(
            history
                .iter()
                .any(|entry| entry["status"] == status && entry["revision"] == revision + 1)
        );
        check_public_review(archive, turn, summary).await?;
    }
    review_request(
        &review,
        Method::POST,
        &path,
        Some(approval),
        StatusCode::CONFLICT,
    )
    .await?;
    check_public_review(archive, turn, None).await?;
    let long = "Mr. EXAMPLE. Section 702 raises questions about the privacy of American citizens. "
        .to_owned()
        + &"The committee heard detailed testimony on this topic during its hearings. ".repeat(4);
    for (ordinal, body) in [
        (2, "Mr. EXAMPLE. Mr. Speaker, I demand a recorded vote."),
        (
            3,
            "Mr. EXAMPLE. Had I been present, I would have voted yes.",
        ),
        (4, long.as_str()),
    ] {
        sqlx::query("INSERT INTO floor_turns VALUES ($1,$2,'H123','EXAMPLE',$3)")
            .bind(version)
            .bind(ordinal)
            .bind(body)
            .execute(pool)
            .await?;
    }
    for _ in 0..2 {
        crate::review::automate(pool, Some(version)).await?;
    }
    let states: Vec<(String, i32)> = sqlx::query_as(
        "SELECT status,revision FROM review_queue WHERE version_id=$1 ORDER BY ordinal",
    )
    .bind(version)
    .fetch_all(pool)
    .await?;
    ensure!(
        states
            == [
                ("withdrawn".into(), 5),
                ("rejected".into(), 1),
                ("deferred".into(), 1),
                ("approved".into(), 1)
            ],
        "Unexpected states {states:?}"
    );
    let response = archive
        .clone()
        .oneshot(Request::get("/archive/statements/X000001").body(Body::empty())?)
        .await?;
    let bytes = to_bytes(response.into_body(), 65536).await?;
    let text = String::from_utf8_lossy(&bytes);
    ensure!(text.contains("source_index") && !text.contains("raises") && !text.contains("present"));
    Ok(())
}

async fn review_request(
    review: &Router,
    method: Method,
    path: &str,
    body: Option<Value>,
    expected: StatusCode,
) -> Result<Value> {
    let response = review
        .clone()
        .oneshot(
            Request::builder()
                .method(method)
                .uri(path)
                .header("authorization", "Bearer test-secret")
                .header("host", "127.0.0.1:3001")
                .header("origin", "http://127.0.0.1:3001")
                .header("content-type", "application/json")
                .body(body.map_or_else(Body::empty, |value| Body::from(value.to_string())))?,
        )
        .await?;
    let status = response.status();
    let body = to_bytes(response.into_body(), 65536).await?;
    ensure!(
        status == expected,
        "{path} returned {status}, expected {expected}: {}",
        String::from_utf8_lossy(&body)
    );
    if status.is_success() && !body.is_empty() {
        Ok(serde_json::from_slice(&body)?)
    } else {
        Ok(Value::Null)
    }
}

async fn check_public_review(archive: &Router, turn: &str, summary: Option<&str>) -> Result<()> {
    let response = archive
        .clone()
        .oneshot(Request::get("/archive/statements/X000001").body(Body::empty())?)
        .await?;
    ensure!(response.status() == StatusCode::OK);
    let body = to_bytes(response.into_body(), 65536).await?;
    let data: Value = serde_json::from_slice(&body)?;
    let statements = data.as_array().context("expected public statement array")?;
    ensure!(statements.len() == 1 + usize::from(summary.is_some()));
    ensure!(
        statements
            .iter()
            .any(|entry| entry["summary"] == "Selected summary")
    );
    if let Some(summary) = summary {
        ensure!(statements.iter().any(|entry| entry["summary"] == summary));
    }
    let response_text = String::from_utf8_lossy(&body);
    ensure!(!response_text.contains(turn) && !response_text.contains("Private review note"));
    Ok(())
}

async fn current_cast(pool: &PgPool) -> Result<(i64, String, Option<String>)> {
    Ok(
        sqlx::query_as("SELECT version_id, choice, bioguide FROM casts")
            .fetch_one(pool)
            .await?,
    )
}

async fn check_analysis(pool: &PgPool) -> Result<()> {
    for (i, (own, peer, third)) in [
        ("Aye", "No", "Not Voting"),
        ("Yea", "Yea", "Nay"),
        ("Present", "Yea", "Yea"),
        ("Not Voting", "Nay", "Nay"),
        ("Nay", "No", "No"),
    ]
    .into_iter()
    .enumerate()
    {
        let casts = [own, peer, third]
            .into_iter()
            .enumerate()
            .map(|(j, choice)| Cast {
                source_id: format!("X00000{}", j + 1),
                name: "Test".into(),
                state: "OR".into(),
                party: "D".into(),
                choice: choice.into(),
            })
            .collect();
        let roll = super::Roll {
            chamber: "house".into(),
            congress: 118,
            session: 2,
            number: 1 + i as i32,
            date: "2024-01-04".into(),
            question: "On Passage".into(),
            result: "Passed".into(),
            measure: Some("H R 7888".into()),
            amendment: None,
            description: None,
            casts,
        };
        store::roll(pool, &roll, "https://example.test/house", &[i as u8]).await?;
    }
    let api = crate::analysis::routes(pool.clone());
    let response = api
        .oneshot(Request::get("/archive/analysis/X000001?peer=X000002").body(Body::empty())?)
        .await?;
    ensure!(response.status() == StatusCode::OK);
    let result: Value = serde_json::from_slice(&to_bytes(response.into_body(), 65536).await?)?;
    ensure!(
        result
            == json!({"years":[{"year":2024,"party":"D","chamber":"house","recorded":5,"participated":4,"party_comparable":2,"party_agree":1,"shared":3,"agree":2}]}),
        "unexpected metrics {result}"
    );
    let linked: i64 =
        sqlx::query_scalar("SELECT count(*) FROM roll_bills WHERE bill_id='118-hr-7888'")
            .fetch_one(pool)
            .await?;
    ensure!(linked == 5);
    let spectrum = crate::spectrum::routes(pool.clone());
    for (path, key) in [
        (
            "/archive/spectrum/history.json?chamber=house&congress=118",
            None,
        ),
        (
            "/archive/spectrum/validation.json?chamber=house&congress=118",
            Some("periods"),
        ),
    ] {
        let response = spectrum
            .clone()
            .oneshot(Request::get(path).body(Body::empty())?)
            .await?;
        ensure!(response.status() == StatusCode::OK, "{path}");
        let result: Value = serde_json::from_slice(&to_bytes(response.into_body(), 65536).await?)?;
        let periods = key.map_or(&result, |key| &result[key]);
        ensure!(periods.as_array().map(Vec::len) == Some(1) && periods[0]["congress"] == 118);
    }
    sqlx::query(
        "INSERT INTO bill_records(id,title,subjects,locator,sha256)
        VALUES ('118-hr-7888','Coastal restoration','{}','example','a'),
               ('118-s-1','Coastal protection','{}','example','b')",
    )
    .execute(pool)
    .await?;
    crate::ideas::rebuild(pool).await?;
    let api = crate::idea_routes::routes(pool.clone());
    for path in [
        "/archive/ideas/search?q=H.R.%207888",
        "/archive/ideas/118-hr-7888?member=X000001",
        "/archive/roles/X000001",
    ] {
        let router = if path.contains("roles") {
            crate::archive::routes(pool.clone())
        } else {
            api.clone()
        };
        let response = router
            .oneshot(Request::get(path).body(Body::empty())?)
            .await?;
        ensure!(response.status() == StatusCode::OK, "{path}");
        let body: Value = serde_json::from_slice(&to_bytes(response.into_body(), 65536).await?)?;
        if path.contains("search") {
            ensure!(body[0]["id"] == "118-hr-7888");
        } else if path.contains("roles") {
            ensure!(body == json!({"committees":[],"leadership":[]}));
        } else {
            ensure!(
                body["related"][0]["id"] == "118-s-1" && body["votes"][0]["choice"] == "Nay",
                "{body}"
            );
        }
    }
    Ok(())
}

async fn check_tallies(pool: &PgPool) -> Result<()> {
    // The two independent Nays have no roster entries. Both still count.
    let mut roll = super::Roll {
        chamber: "senate".into(),
        congress: 119,
        session: 1,
        number: 372,
        date: "2025-07-01".into(),
        question: "On Passage of the Bill H.R. 1".into(),
        result: "Bill Passed".into(),
        measure: Some("H.R. 1".into()),
        amendment: None,
        description: None,
        casts: (0..100)
            .map(|i| Cast {
                source_id: format!("T{i:03}"),
                name: "Test".into(),
                state: "VT".into(),
                party: match i {
                    0..=49 => "R",
                    50..=97 => "D",
                    _ => "I",
                }
                .into(),
                choice: if i < 50 { "Yea" } else { "Nay" }.into(),
            })
            .collect(),
    };
    let locator = "https://example.test/roll";
    store::roll(pool, &roll, locator, b"passage").await?;
    roll.measure = Some("H.R. 4".into());
    roll.question = "On the Motion to Discharge H.R. 4".into();
    roll.date = "2025-07-15".into();
    roll.number = 393;
    store::roll(pool, &roll, locator, b"ordinary tie").await?;
    roll.number = 391;
    store::roll(pool, &roll, locator, b"motion").await?;
    for cast in &mut roll.casts[98..] {
        cast.choice = "Yea".into();
    }
    let error = store::roll(pool, &roll, locator, b"bad replacement")
        .await
        .unwrap_err();
    ensure!(error.to_string().contains("52–48"));
    crate::spectrum::check_senate_tallies(pool).await
}
