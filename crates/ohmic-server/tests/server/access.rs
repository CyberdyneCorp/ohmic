//! Who may use the server.

use ohmic_server::{Config, Server, Token};
use serde_json::json;

use crate::client::{RC, Running};

const SECRET: &str = "correct-horse-battery-staple";

fn guarded() -> Running {
    Running::with(|config| config.token = Some(Token::new(SECRET).unwrap()))
}

#[test]
fn a_token_protects_everything_but_health_and_the_description() {
    let server = guarded();
    let status = |path: &str, value: &str| {
        server.request("GET", path, &[("Authorization", value)], b"").status
    };
    for path in ["/v1/version", "/v1/jobs", "/v1/jobs/1", "/v1/jobs/1/tables/0", "/v1/nothing"] {
        let answer = server.get(path);
        assert_eq!((answer.status, answer.code().as_str()), (401, "token"), "{path}");
        assert_eq!(answer.header("www-authenticate"), Some("Bearer"));
        assert!(!String::from_utf8_lossy(&answer.body).contains(SECRET));
    }
    assert_eq!(server.get("/v1/health").status, 200);
    assert_eq!(server.get("/v1/openapi.json").status, 200);
    assert_eq!(status("/v1/version", &format!("Bearer {SECRET}")), 200);
    assert_eq!(status("/v1/version", &format!("bearer {SECRET}")), 200);
    for wrong in ["", "Bearer", "Bearer ", SECRET, "Basic x", &format!("Bearer {SECRET}x")] {
        assert_eq!(status("/v1/version", wrong), 401, "{wrong}");
    }
    let headers = [("Content-Type", "application/json")];
    let body = json!({ "netlist": RC }).to_string();
    assert_eq!(server.request("POST", "/v1/jobs", &headers, body.as_bytes()).status, 401);
    assert_eq!(server.get(&format!("/v1/version?token={SECRET}")).status, 401);
}

#[test]
fn other_web_pages_cannot_use_a_local_server() {
    let server = Running::new();
    let get = |headers: &[(&str, &str)]| server.request("GET", "/v1/version", headers, b"");
    assert_eq!(get(&[]).status, 200);
    let answer = get(&[("Origin", "https://evil.example")]);
    assert_eq!((answer.status, answer.code().as_str()), (403, "origin"));
    assert_eq!(answer.header("access-control-allow-origin"), None);
    assert_eq!(get(&[("Origin", "null")]).status, 403);
    // A name that an attacker points at this computer.
    let answer = get(&[("Host", "evil.example:8088")]);
    assert_eq!((answer.status, answer.code().as_str()), (403, "host"));
}

#[test]
fn a_chosen_origin_may_use_the_server() {
    let page = "https://lab.example.com";
    let server = Running::with(|config| {
        config.origins = vec![page.to_owned()];
        config.token = Some(Token::new(SECRET).unwrap());
    });
    let preflight = server.request("OPTIONS", "/v1/jobs", &[("Origin", page)], b"");
    assert_eq!(preflight.status, 204);
    assert_eq!(preflight.header("access-control-allow-origin"), Some(page));
    assert!(preflight.header("access-control-allow-headers").unwrap().contains("authorization"));
    let secret = format!("Bearer {SECRET}");
    let headers = [("Origin", page), ("Authorization", secret.as_str())];
    let answer = server.request("GET", "/v1/version", &headers, b"");
    assert_eq!((answer.status, answer.header("access-control-allow-origin")), (200, Some(page)));
    // The page may read why it was refused, but permission does not replace the token.
    let answer = server.request("GET", "/v1/version", &headers[..1], b"");
    assert_eq!((answer.status, answer.header("access-control-allow-origin")), (401, Some(page)));
    let other = [("Origin", "https://lab.example.com.evil.example")];
    assert_eq!(server.request("OPTIONS", "/v1/jobs", &other, b"").status, 403);
}

#[test]
fn an_open_address_without_a_token_is_refused() {
    let open = |everyone| Config {
        address: "0.0.0.0:0".parse().unwrap(),
        open_to_everyone: everyone,
        ..Config::default()
    };
    let error = Server::bind(open(false)).err().unwrap();
    assert!(error.to_string().contains("token"), "{error}");
    assert!(Server::bind(open(true)).is_ok());
}
