use super::{Case, app, export};
use axum::{
    Router,
    body::{Body, to_bytes},
    http::{Request, StatusCode, header},
    response::Response,
};
use tower::ServiceExt;

async fn get(router: Router, path: &str) -> Response {
    let response = router
        .oneshot(Request::builder().uri(path).body(Body::empty()).unwrap())
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK, "{path}");
    response
}

#[tokio::test]
async fn serves_case_json() {
    let case = Case::load().unwrap();
    let expected = serde_json::to_value(&case).unwrap();
    let response = get(app(case, false).unwrap(), "/case.json").await;
    assert_eq!(response.headers()[header::CONTENT_TYPE], "application/json");
    let bytes = to_bytes(response.into_body(), usize::MAX).await.unwrap();
    assert_eq!(
        serde_json::from_slice::<serde_json::Value>(&bytes).unwrap(),
        expected
    );
}

#[tokio::test]
async fn serves_csv_downloads_matching_exports() {
    let case = Case::load().unwrap();
    let exports = [
        ("votes.csv", export::votes(&case.votes).unwrap()),
        ("evidence.csv", export::evidence(&case.evidence).unwrap()),
    ];
    let router = app(case, false).unwrap();
    for (filename, expected) in exports {
        let response = get(router.clone(), &format!("/{filename}")).await;
        assert_eq!(
            response.headers()[header::CONTENT_TYPE],
            "text/csv; charset=utf-8"
        );
        assert_eq!(
            response.headers()[header::CONTENT_DISPOSITION],
            format!("attachment; filename={filename}")
        );
        let bytes = to_bytes(response.into_body(), usize::MAX).await.unwrap();
        assert_eq!(bytes.as_ref(), expected.as_slice(), "{filename}");
    }
}

#[tokio::test]
async fn serves_javascript_modules() {
    let router = app(Case::load().unwrap(), false).unwrap();
    let assets = [
        (
            "/records.mjs",
            "text/javascript",
            include_str!("records.mjs"),
        ),
        ("/app.mjs", "text/javascript", include_str!("app.mjs")),
    ];
    for (path, media_type, expected) in assets {
        let response = get(router.clone(), path).await;
        let content_type = response.headers()[header::CONTENT_TYPE].to_str().unwrap();
        assert_eq!(content_type.split(';').next(), Some(media_type), "{path}");
        let bytes = to_bytes(response.into_body(), usize::MAX).await.unwrap();
        assert_eq!(bytes.as_ref(), expected.as_bytes(), "{path}");
    }
}

#[tokio::test]
async fn home_and_case_share_navigation_for_available_features() {
    for archive in [false, true] {
        let router = app(Case::load().unwrap(), archive).unwrap();
        for (path, heading) in [
            ("/", "How Congress votes"),
            ("/section-702", "Section 702 and the warrant vote"),
        ] {
            let response = get(router.clone(), path).await;
            assert!(
                response.headers()[header::CONTENT_TYPE]
                    .to_str()
                    .unwrap()
                    .starts_with("text/html")
            );
            let bytes = to_bytes(response.into_body(), usize::MAX).await.unwrap();
            let html = std::str::from_utf8(&bytes).unwrap();
            assert!(html.contains(&format!("<h1>{heading}</h1>")));
            assert!(html.contains(r#"class="brand" href="/""#));
            assert!(html.contains(r#"href="/section-702""#));
            assert_eq!(
                html.contains(r#"href="/archive/spectrum?chamber=senate""#),
                archive
            );
        }
    }
}
