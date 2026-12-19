use axum::Router;
use axum::extract::{Request, State};
use axum::http::{HeaderMap, HeaderName, HeaderValue, Method, StatusCode, header};
use axum::middleware::{self, Next};
use axum::response::Response;
use sha2::{Digest, Sha256};
use subtle::ConstantTimeEq;

const HOST: &str = "127.0.0.1:3001";
const ORIGIN: &str = "http://127.0.0.1:3001";

pub fn protect(api: Router, token: String) -> Router {
    let digest: [u8; 32] = Sha256::digest(token.as_bytes()).into();
    api.layer(middleware::from_fn_with_state(digest, authorize))
}

async fn authorize(
    State(expected): State<[u8; 32]>,
    request: Request,
    next: Next,
) -> Result<Response, StatusCode> {
    let headers = request.headers();
    if single_header(headers, header::HOST)
        .ok()
        .flatten()
        .map(HeaderValue::as_bytes)
        != Some(HOST.as_bytes())
    {
        return Err(StatusCode::FORBIDDEN);
    }

    match single_header(headers, header::ORIGIN) {
        Ok(Some(origin)) if origin.as_bytes() == ORIGIN.as_bytes() => {}
        Ok(None) if request.method() != Method::POST => {}
        _ => return Err(StatusCode::FORBIDDEN),
    }

    let token = single_header(headers, header::AUTHORIZATION)
        .ok()
        .flatten()
        .and_then(|value| value.as_bytes().strip_prefix(b"Bearer "))
        .filter(|value| !value.is_empty())
        .ok_or(StatusCode::UNAUTHORIZED)?;
    let digest: [u8; 32] = Sha256::digest(token).into();
    if !bool::from(expected.ct_eq(&digest)) {
        return Err(StatusCode::UNAUTHORIZED);
    }

    Ok(next.run(request).await)
}

fn single_header(headers: &HeaderMap, name: HeaderName) -> Result<Option<&HeaderValue>, ()> {
    let values = headers.get_all(name);
    let mut values = values.iter();
    let value = values.next();
    if values.next().is_some() {
        return Err(());
    }
    Ok(value)
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::body::Body;
    use axum::routing::get;
    use tower::ServiceExt;

    async fn status(method: Method, headers: &[(&str, &str)]) -> StatusCode {
        let api = protect(
            Router::new().route("/", get(|| async {}).post(|| async {})),
            "expected-token".into(),
        );
        let mut request = Request::builder().method(method).uri("/");
        for (name, value) in headers {
            request = request.header(*name, *value);
        }
        api.oneshot(request.body(Body::empty()).unwrap())
            .await
            .unwrap()
            .status()
    }

    #[tokio::test]
    async fn requires_bearer_token_on_reads_and_writes() {
        for method in [Method::GET, Method::POST] {
            for (credentials, expected) in [
                (None, StatusCode::UNAUTHORIZED),
                (Some("Bearer wrong-token"), StatusCode::UNAUTHORIZED),
                (Some("Bearer expected-token"), StatusCode::OK),
            ] {
                let mut headers = vec![("host", HOST), ("origin", ORIGIN)];
                if let Some(credentials) = credentials {
                    headers.push(("authorization", credentials));
                }
                assert_eq!(status(method.clone(), &headers).await, expected);
            }
        }
    }

    #[tokio::test]
    async fn enforces_host_and_origin() {
        let auth = ("authorization", "Bearer expected-token");
        let host = ("host", HOST);
        let origin = ("origin", ORIGIN);
        assert_eq!(status(Method::GET, &[auth, host]).await, StatusCode::OK);
        assert_eq!(
            status(Method::POST, &[auth, host]).await,
            StatusCode::FORBIDDEN
        );
        for headers in [
            vec![auth, origin],
            vec![auth, ("host", "localhost:3001"), origin],
            vec![auth, host, ("origin", "http://localhost:3001")],
            vec![auth, host, host, origin],
            vec![auth, host, origin, origin],
        ] {
            assert_eq!(status(Method::GET, &headers).await, StatusCode::FORBIDDEN);
        }
        assert_eq!(
            status(Method::GET, &[auth, auth, host]).await,
            StatusCode::UNAUTHORIZED
        );
    }
}
