use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, RwLock};
use std::time::Duration;

use dsh_piggy_room_server::admin::AdminService;
use dsh_piggy_room_server::audit::AuditLog;
use dsh_piggy_room_server::config::{Config, WhitelistMatch, WhitelistMode};
use dsh_piggy_room_server::moderation::{
    BanKind, ModerationPaths, ModerationStore, NewBan, NewWhitelistEntry,
};
use dsh_piggy_room_server::room::KickFilter;
use dsh_piggy_room_server::server::{RoomAdmin, ServerServices};
use dsh_piggy_room_server::tls::TlsMaterials;
use dsh_piggy_room_server::util::{format_timestamp, now_ms};
use dsh_piggy_room_server::{start_server, ServerHandle, ServerOptions};
use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::pki_types::{CertificateDer, ServerName, UnixTime};
use rustls::{DigitallySignedStruct, SignatureScheme};
use serde_json::{json, Value};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio_rustls::TlsConnector;

const CODE: &str = "7K2M";
static NEXT_TEST_DIR: AtomicU64 = AtomicU64::new(1);

struct TestServer {
    base: String,
    port: u16,
    handle: ServerHandle,
    client: reqwest::Client,
    dir: Option<PathBuf>,
    moderation: Option<Arc<ModerationStore>>,
    audit: Option<Arc<AuditLog>>,
    config: Option<Arc<RwLock<Config>>>,
}

impl TestServer {
    async fn start(options: ServerOptions) -> Self {
        let handle = start_server(options).await.expect("room server starts");
        let port = handle.port();
        let client = reqwest::Client::builder()
            .timeout(Duration::from_secs(25))
            .build()
            .expect("client");
        Self {
            base: format!("http://127.0.0.1:{port}"),
            port,
            handle,
            client,
            dir: None,
            moderation: None,
            audit: None,
            config: None,
        }
    }

    async fn start_default() -> Self {
        Self::start(ServerOptions::default()).await
    }

    /// 管理面测试服务：真实 ModerationStore/AuditLog/config 锁 + 网络层。
    async fn start_managed(name: &str, configure: impl FnOnce(&mut Config)) -> Self {
        let dir = test_dir(name);
        let mut config = Config::default();
        config.moderation.data_dir = dir.display().to_string();
        config.admin.audit_log = dir.join("audit.log").display().to_string();
        configure(&mut config);
        let moderation =
            Arc::new(ModerationStore::load(ModerationPaths::new(&dir)).expect("moderation store"));
        let audit = Arc::new(
            AuditLog::open(dir.join("audit.log"), 10 * 1024 * 1024, 30).expect("audit log"),
        );
        let config = Arc::new(RwLock::new(config));
        let options = ServerOptions {
            services: ServerServices {
                moderation: Some(moderation.clone()),
                audit: Some(audit.clone()),
                config: Some(config.clone()),
            },
            ..Default::default()
        };
        let handle = start_server(options).await.expect("managed server starts");
        let port = handle.port();
        let client = reqwest::Client::builder()
            .timeout(Duration::from_secs(25))
            .build()
            .expect("client");
        Self {
            base: format!("http://127.0.0.1:{port}"),
            port,
            handle,
            client,
            dir: Some(dir),
            moderation: Some(moderation),
            audit: Some(audit),
            config: Some(config),
        }
    }

    async fn post(&self, path: &str, body: &Value) -> (u16, Value) {
        let (status, _, body) = self.post_with_headers(path, body).await;
        (status, body)
    }

    async fn post_with_headers(
        &self,
        path: &str,
        body: &Value,
    ) -> (u16, reqwest::header::HeaderMap, Value) {
        let response = self
            .client
            .post(format!("{}{}", self.base, path))
            .json(body)
            .send()
            .await
            .expect("request");
        let status = response.status().as_u16();
        let headers = response.headers().clone();
        let body = response.json().await.expect("json response");
        (status, headers, body)
    }

    async fn get(&self, path: &str) -> (u16, reqwest::header::HeaderMap, Value) {
        let response = self
            .client
            .get(format!("{}{}", self.base, path))
            .send()
            .await
            .expect("request");
        let status = response.status().as_u16();
        let headers = response.headers().clone();
        let body = response.json().await.expect("json response");
        (status, headers, body)
    }

    async fn post_auth(&self, path: &str, token: &str, body: &Value) -> (u16, Value) {
        let response = self
            .client
            .post(format!("{}{}", self.base, path))
            .header("authorization", format!("Bearer {token}"))
            .json(body)
            .send()
            .await
            .expect("request");
        let status = response.status().as_u16();
        let body = response.json().await.expect("json response");
        (status, body)
    }

    async fn join(&self, client_id: &str, name: &str) -> (u16, Value) {
        self.post(
            "/v1/room/join",
            &json!({
                "clientId": client_id,
                "code": CODE,
                "profile": profile(name),
            }),
        )
        .await
    }

    async fn join_with_identity(
        &self,
        client_id: &str,
        name: &str,
        identity: Option<Value>,
    ) -> (u16, Value) {
        let mut body = json!({
            "clientId": client_id,
            "code": CODE,
            "profile": profile(name),
        });
        if let Some(identity) = identity {
            body["identity"] = identity;
        }
        self.post("/v1/room/join", &body).await
    }

    fn moderation(&self) -> &Arc<ModerationStore> {
        self.moderation.as_ref().expect("managed moderation")
    }

    fn audit(&self) -> &Arc<AuditLog> {
        self.audit.as_ref().expect("managed audit")
    }

    fn config(&self) -> &Arc<RwLock<Config>> {
        self.config.as_ref().expect("managed config")
    }

    fn dir(&self) -> &PathBuf {
        self.dir.as_ref().expect("managed dir")
    }

    async fn close(self) {
        self.handle.close().await;
        if let Some(dir) = self.dir {
            let _ = std::fs::remove_dir_all(dir);
        }
    }
}

fn test_dir(name: &str) -> PathBuf {
    let dir = std::env::current_dir()
        .expect("cwd")
        .join("target")
        .join("test-tmp")
        .join(format!(
            "{}-{}-{name}",
            std::process::id(),
            NEXT_TEST_DIR.fetch_add(1, Ordering::SeqCst)
        ));
    if dir.exists() {
        let _ = std::fs::remove_dir_all(&dir);
    }
    std::fs::create_dir_all(&dir).expect("test dir");
    dir
}

fn soft_identity(install: &str, machine: &str) -> Value {
    json!({
        "v": 1,
        "installId": install,
        "machineCode": machine,
        "pigId": "pig-test",
    })
}

async fn join_with_identity_value(
    server: &TestServer,
    client_id: &str,
    name: &str,
    identity: &Value,
) -> (u16, Value) {
    server
        .join_with_identity(client_id, name, Some(identity.clone()))
        .await
}

fn profile(name: &str) -> Value {
    json!({
        "name": name,
        "level": 12,
        "stage": "piglet",
        "art": "",
        "emoji": "🐖",
        "size": 1,
        "label": "",
        "care": { "satiety": 70, "cleanliness": 80, "happiness": 90 },
        "actions": {
            "feed": { "ready": true, "waitSeconds": 0, "blocked": null },
            "bathe": { "ready": true, "waitSeconds": 0, "blocked": null },
            "play": { "ready": true, "waitSeconds": 0, "blocked": null },
            "pet": { "ready": true, "waitSeconds": 0, "blocked": null }
        },
        "mood": "happy",
        "moodLabel": "开心",
        "status": {
            "level": { "level": 12, "percent": 10, "toNext": 90, "maxed": false, "titleEmoji": "", "titleLabel": "" },
            "health": 5, "healthPercent": 100, "maxHealth": 5,
            "traits": { "intel": 1, "charm": 1, "strong": 1 },
            "weight": "",
            "bodyWeight": null,
            "mood": "happy", "moodLabel": "开心",
            "illness": null
        },
        "card": {
            "birthday": "", "zodiac": null, "personality": null,
            "catchphrase": "", "motto": "", "counts": null
        }
    })
}

fn token_of(body: &Value) -> String {
    body["token"].as_str().expect("token").to_string()
}

fn player_id_of(body: &Value) -> String {
    body["playerId"].as_str().expect("playerId").to_string()
}

fn version_of(body: &Value) -> u64 {
    body["version"].as_u64().expect("version")
}

fn assert_error(body: &Value, reason: &str) {
    assert_eq!(body["ok"], false);
    assert_eq!(body["reason"], reason);
}

async fn raw_request(port: u16, request: String) -> (u16, String) {
    let mut stream = TcpStream::connect(("127.0.0.1", port))
        .await
        .expect("connect");
    stream
        .write_all(request.as_bytes())
        .await
        .expect("write request");
    let mut buffer = Vec::new();
    tokio::time::timeout(Duration::from_secs(5), stream.read_to_end(&mut buffer))
        .await
        .expect("response timeout")
        .expect("read response");
    let text = String::from_utf8_lossy(&buffer).to_string();
    parse_http_response(&text)
}

fn raw_json_request(port: u16, extra_headers: &str, body: &str) -> String {
    format!(
        "POST /v1/room/join HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nContent-Type: application/json\r\n{extra_headers}Content-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    )
}

fn parse_http_response(text: &str) -> (u16, String) {
    let status = text
        .lines()
        .next()
        .and_then(|line| line.split_whitespace().nth(1))
        .and_then(|value| value.parse::<u16>().ok())
        .expect("status line");
    let body = text
        .split_once("\r\n\r\n")
        .map(|(_, body)| body.to_string())
        .unwrap_or_default();
    (status, body)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn join_state_update_care_leave_flow() {
    let server = TestServer::start_default().await;
    let (status, joined_a) = server.join("flow-a", "甲").await;
    assert_eq!(status, 200);
    assert_eq!(joined_a["ok"], true);
    let token_a = token_of(&joined_a);
    assert_eq!(token_a.len(), 64);
    assert!(token_a
        .bytes()
        .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte)));
    let id_a = player_id_of(&joined_a);
    let version = version_of(&joined_a);
    assert!(version >= 2);
    assert_eq!(joined_a["room"]["code"], CODE);
    assert_eq!(joined_a["room"]["hostId"], Value::Null);
    assert_eq!(joined_a["players"].as_array().unwrap().len(), 1);
    assert_eq!(joined_a["players"][0]["id"], id_a);
    assert_eq!(joined_a["players"][0]["host"], false);
    assert_eq!(joined_a["players"][0]["name"], "甲");
    assert_eq!(joined_a["careEvents"].as_array().unwrap().len(), 0);
    assert_eq!(joined_a["careResults"].as_array().unwrap().len(), 0);

    let (status, state) = server
        .post_auth("/v1/room/state", &token_a, &json!({ "since": version - 1 }))
        .await;
    assert_eq!(status, 200);
    assert_eq!(state["version"], version);

    let (status, updated) = server
        .post_auth(
            "/v1/room/update",
            &token_a,
            &json!({ "rev": 1, "x": 0.2, "y": 0.3, "facing": -1, "emote": "wave", "targetId": "" }),
        )
        .await;
    assert_eq!(status, 200);
    assert_eq!(updated["ok"], true);
    let update_version = version_of(&updated);
    assert!(update_version > version);

    let (status, state) = server
        .post_auth(
            "/v1/room/state",
            &token_a,
            &json!({ "since": update_version - 1 }),
        )
        .await;
    assert_eq!(status, 200);
    let player = &state["players"][0];
    assert_eq!(player["x"], 0.2);
    assert_eq!(player["y"], 0.3);
    assert_eq!(player["facing"], -1);
    assert_eq!(player["emote"], "wave");
    assert_eq!(player["emoteTarget"], id_a);
    assert!(player["emoteAt"].as_u64().unwrap() > 0);

    let (status, joined_b) = server.join("flow-b", "乙").await;
    assert_eq!(status, 200);
    let token_b = token_of(&joined_b);
    let id_b = player_id_of(&joined_b);
    let version = version_of(&joined_b);
    let players = joined_b["players"].as_array().unwrap();
    assert_eq!(players.len(), 2);
    assert_eq!(players[0]["id"], id_a);
    assert_eq!(players[1]["id"], id_b);
    assert_eq!(players[1]["x"], 0.66);
    assert_eq!(players[1]["row"], 1);

    let (status, care) = server
        .post_auth(
            "/v1/room/care",
            &token_a,
            &json!({ "targetId": id_b, "itemKey": "apple-1", "op": "feed", "nonce": "n-1" }),
        )
        .await;
    assert_eq!(status, 200);
    assert_eq!(care["ok"], true);
    assert!(care["eventId"].as_str().unwrap().len() >= 32);

    let (status, state) = server
        .post_auth("/v1/room/state", &token_a, &json!({ "since": version - 1 }))
        .await;
    assert_eq!(status, 200);
    assert_eq!(state["careEvents"].as_array().unwrap().len(), 1);
    assert_eq!(state["careEvents"][0]["from"], id_a);
    assert_eq!(state["careEvents"][0]["targetId"], id_b);
    assert_eq!(state["careEvents"][0]["itemKey"], "apple-1");
    assert_eq!(state["careEvents"][0]["nonce"], "n-1");

    let (status, result) = server
        .post_auth(
            "/v1/room/care-result",
            &token_b,
            &json!({
                "targetId": id_b, "nonce": "n-1", "ok": true, "reason": "",
                "care": { "satiety": 10, "cleanliness": 20, "happiness": 30 }
            }),
        )
        .await;
    assert_eq!(status, 200);
    let result_version = version_of(&result);
    let (status, state) = server
        .post_auth(
            "/v1/room/state",
            &token_b,
            &json!({ "since": result_version - 1 }),
        )
        .await;
    assert_eq!(status, 200);
    assert_eq!(state["careResults"].as_array().unwrap().len(), 1);
    assert_eq!(state["careResults"][0]["targetId"], id_b);
    assert_eq!(state["careResults"][0]["ok"], true);
    assert_eq!(state["players"][1]["care"]["satiety"], 10);

    let (status, left) = server
        .post_auth("/v1/room/leave", &token_a, &json!({}))
        .await;
    assert_eq!(status, 200);
    assert_eq!(left, json!({ "ok": true }));
    let (status, gone) = server
        .post_auth("/v1/room/state", &token_a, &json!({ "since": 0 }))
        .await;
    assert_eq!(status, 401);
    assert_error(&gone, "unauthorized");
    assert_eq!(server.handle.room().player_count(), 1);

    let (status, _) = server
        .post_auth("/v1/room/leave", &token_b, &json!({}))
        .await;
    assert_eq!(status, 200);
    server.close().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn long_poll_is_woken_by_the_next_bump() {
    let server = TestServer::start_default().await;
    let (_, joined) = server.join("poll-a", "甲").await;
    let token = token_of(&joined);
    let since = version_of(&joined);

    let started = std::time::Instant::now();
    let poll = tokio::spawn({
        let client = server.client.clone();
        let url = format!("{}/v1/room/state", server.base);
        let token = token.clone();
        async move {
            let response = client
                .post(url)
                .header("authorization", format!("Bearer {token}"))
                .json(&json!({ "since": since }))
                .send()
                .await
                .expect("poll request");
            let status = response.status().as_u16();
            let body = response.json::<Value>().await.expect("poll body");
            (status, body)
        }
    });
    tokio::time::sleep(Duration::from_millis(250)).await;
    let (status, _) = server.join("poll-b", "乙").await;
    assert_eq!(status, 200);

    let (status, body) = tokio::time::timeout(Duration::from_secs(5), poll)
        .await
        .expect("long poll should wake")
        .expect("poll task");
    assert_eq!(status, 200);
    assert!(version_of(&body) > since);
    assert_eq!(body["players"].as_array().unwrap().len(), 2);
    assert!(
        started.elapsed() >= Duration::from_millis(250),
        "poll returned before the bump"
    );
    assert!(started.elapsed() < Duration::from_secs(5));
    server.close().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn authentication_host_origin_and_shape_errors() {
    let server = TestServer::start_default().await;
    let (status, joined) = server.join("errors-a", "甲").await;
    assert_eq!(status, 200);
    let token = token_of(&joined);
    let id = player_id_of(&joined);
    let version = version_of(&joined);

    let response = server
        .client
        .post(format!("{}/v1/room/state", server.base))
        .json(&json!({ "since": 0 }))
        .send()
        .await
        .expect("request");
    assert_eq!(response.status().as_u16(), 401);
    assert_error(&response.json().await.unwrap(), "unauthorized");

    let response = server
        .client
        .post(format!("{}/v1/room/state", server.base))
        .header("authorization", "Bearer not-a-token")
        .json(&json!({ "since": 0 }))
        .send()
        .await
        .expect("request");
    assert_eq!(response.status().as_u16(), 401);

    let response = server
        .client
        .post(format!("{}/v1/room/join", server.base))
        .body("{}")
        .send()
        .await
        .expect("request");
    assert_eq!(response.status().as_u16(), 415);
    assert_error(&response.json().await.unwrap(), "json-required");

    let response = server
        .client
        .post(format!("{}/v1/room/join", server.base))
        .header("content-type", "text/plain")
        .body("{}")
        .send()
        .await
        .expect("request");
    assert_eq!(response.status().as_u16(), 415);

    let response = server
        .client
        .post(format!("{}/v1/room/join", server.base))
        .header("content-type", "application/json")
        .body("not json")
        .send()
        .await
        .expect("request");
    assert_eq!(response.status().as_u16(), 400);
    assert_error(&response.json().await.unwrap(), "invalid-json");

    let response = server
        .client
        .post(format!("{}/v1/room/join", server.base))
        .json(&json!({ "clientId": "x", "code": CODE }))
        .send()
        .await
        .expect("request");
    assert_eq!(response.status().as_u16(), 400);
    assert_error(&response.json().await.unwrap(), "join-shape-invalid");

    let response = server
        .client
        .post(format!("{}/v1/room/join", server.base))
        .json(&json!({ "clientId": "bad id", "code": CODE, "profile": profile("x") }))
        .send()
        .await
        .expect("request");
    assert_eq!(response.status().as_u16(), 400);
    assert_error(&response.json().await.unwrap(), "client-id-invalid");

    let response = server
        .client
        .post(format!("{}/v1/room/join", server.base))
        .json(&json!({ "clientId": "wrong-code", "code": "AAAA", "profile": profile("x") }))
        .send()
        .await
        .expect("request");
    assert_eq!(response.status().as_u16(), 401);
    assert_error(&response.json().await.unwrap(), "room-code-invalid");

    let (status, duplicate) = server.join("errors-a", "甲").await;
    assert_eq!(status, 409);
    assert_error(&duplicate, "client-already-joined");

    let response = server
        .client
        .post(format!("{}/v1/room/join", server.base))
        .header("content-type", "application/json")
        .body(format!("{{\"pad\":\"{}\"}}", "x".repeat(5000)))
        .send()
        .await
        .expect("request");
    assert_eq!(response.status().as_u16(), 413);
    assert_error(&response.json().await.unwrap(), "body-too-large");

    let response = server
        .client
        .get(format!("{}/v1/room/state", server.base))
        .send()
        .await
        .expect("request");
    assert_eq!(response.status().as_u16(), 404);

    let response = server
        .client
        .post(format!("{}/v1/room/nope", server.base))
        .json(&json!({}))
        .send()
        .await
        .expect("request");
    assert_eq!(response.status().as_u16(), 404);
    assert_error(&response.json().await.unwrap(), "not-found");

    let response = server
        .client
        .post(format!("{}/v1/room/join?x=1", server.base))
        .json(&json!({}))
        .send()
        .await
        .expect("request");
    assert_eq!(response.status().as_u16(), 400);
    assert_error(&response.json().await.unwrap(), "query-not-allowed");

    let response = server
        .client
        .post(format!("{}/v1/room/state", server.base))
        .header("authorization", format!("Bearer {token}"))
        .header("origin", "http://evil.example")
        .json(&json!({ "since": 0 }))
        .send()
        .await
        .expect("request");
    assert_eq!(response.status().as_u16(), 403);
    assert_error(&response.json().await.unwrap(), "forbidden");

    let (status, body) = server
        .post_auth("/v1/room/state", &token, &json!({ "since": "0" }))
        .await;
    assert_eq!(status, 400);
    assert_error(&body, "state-shape-invalid");

    let (status, body) = server
        .post_auth(
            "/v1/room/update",
            &token,
            &json!({ "rev": 1, "x": "bad", "y": 0, "facing": 1, "emote": "", "targetId": "" }),
        )
        .await;
    assert_eq!(status, 500);
    assert_error(&body, "server-error");

    let (status, body) = server
        .post_auth(
            "/v1/room/update",
            &token,
            &json!({ "rev": 1, "x": 0.5, "y": 0.2, "facing": 1, "emote": "wave", "targetId": "missing" }),
        )
        .await;
    assert_eq!(status, 400);
    assert_error(&body, "emote-target-invalid");

    let (status, body) = server
        .post_auth(
            "/v1/room/care",
            &token,
            &json!({ "targetId": "missing", "itemKey": "apple", "op": "feed", "nonce": "n" }),
        )
        .await;
    assert_eq!(status, 404);
    assert_error(&body, "care-target-missing");

    let (status, body) = server
        .post_auth("/v1/room/leave", &token, &json!({ "x": 1 }))
        .await;
    assert_eq!(status, 400);
    assert_error(&body, "leave-shape-invalid");

    let raw = raw_json_request(
        server.port,
        "",
        &serde_json::to_string(&json!({
            "clientId": "raw-host",
            "code": CODE,
            "profile": profile("raw"),
        }))
        .unwrap(),
    )
    .replace(
        &format!("Host: 127.0.0.1:{}", server.port),
        "Host: evil.example",
    );
    let (status, body) = raw_request(server.port, raw).await;
    assert_eq!(status, 403);
    assert!(body.contains("forbidden"));

    let (status, body) = raw_request(
        server.port,
        format!(
            "POST /v1/room/join HTTP/1.1\r\nHost: 127.0.0.1:{}\r\nContent-Type: application/json\r\nContent-Type: application/json\r\nContent-Length: 2\r\nConnection: close\r\n\r\n{{}}",
            server.port
        ),
    )
    .await;
    assert_eq!(status, 415);
    assert!(body.contains("json-required"));

    let (status, body) = raw_request(
        server.port,
        {
            let body = "{\"since\":0}";
            format!(
                "POST /v1/room/state HTTP/1.1\r\nHost: 127.0.0.1:{}\r\nAuthorization: Bearer {}\r\nAuthorization: Bearer {}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                server.port,
                token,
                token,
                body.len(),
                body
            )
        },
    )
    .await;
    assert_eq!(status, 401);
    assert!(body.contains("unauthorized"));

    assert!(version >= 2);
    assert!(!id.is_empty());
    server.close().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn join_rate_limit_returns_429() {
    let server = TestServer::start_default().await;
    let mut statuses = Vec::new();
    for index in 0..21 {
        let (status, body) = server
            .post(
                "/v1/room/join",
                &json!({
                    "clientId": format!("rate-{index}"),
                    "code": "AAAA",
                    "profile": profile("x"),
                }),
            )
            .await;
        statuses.push((status, body));
    }
    for (status, body) in &statuses[..20] {
        assert_eq!(*status, 401);
        assert_error(body, "room-code-invalid");
    }
    assert_eq!(statuses[20].0, 429);
    assert_error(&statuses[20].1, "join-rate-limited");
    server.close().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn room_full_returns_429() {
    let server = TestServer::start(ServerOptions {
        join_limit: None,
        ..Default::default()
    })
    .await;
    for index in 0..32 {
        let (status, body) = server
            .join(&format!("full-{index}"), &format!("猪{index}"))
            .await;
        assert_eq!(status, 200, "join {index}: {body}");
    }
    let (status, body) = server.join("full-32", "猪32").await;
    assert_eq!(status, 429);
    assert_error(&body, "room-full");
    assert_eq!(server.handle.room().player_count(), 32);
    server.close().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn no_persistent_host_leave_closes_polls_with_410() {
    let server = TestServer::start(ServerOptions {
        persistent: false,
        ..Default::default()
    })
    .await;
    let (status, joined) = server.join("host-a", "房主").await;
    assert_eq!(status, 200);
    assert_eq!(joined["players"][0]["host"], true);
    assert_eq!(joined["room"]["hostId"], player_id_of(&joined));
    let token = token_of(&joined);
    let since = version_of(&joined);

    let poll = tokio::spawn({
        let client = server.client.clone();
        let url = format!("{}/v1/room/state", server.base);
        let token = token.clone();
        async move {
            let response = client
                .post(url)
                .header("authorization", format!("Bearer {token}"))
                .json(&json!({ "since": since }))
                .send()
                .await
                .expect("poll request");
            (
                response.status().as_u16(),
                response.json::<Value>().await.expect("body"),
            )
        }
    });
    tokio::time::sleep(Duration::from_millis(250)).await;
    let (status, _) = server.post_auth("/v1/room/leave", &token, &json!({})).await;
    assert_eq!(status, 200);

    let (status, body) = tokio::time::timeout(Duration::from_secs(5), poll)
        .await
        .expect("poll should be woken by close")
        .expect("poll task");
    assert_eq!(status, 410);
    assert_error(&body, "host-left");
    server.close().await;
}

#[derive(Debug)]
struct AcceptAnyCertificate;

impl ServerCertVerifier for AcceptAnyCertificate {
    fn verify_server_cert(
        &self,
        _end_entity: &CertificateDer<'_>,
        _intermediates: &[CertificateDer<'_>],
        _server_name: &ServerName<'_>,
        _ocsp_response: &[u8],
        _now: UnixTime,
    ) -> Result<ServerCertVerified, rustls::Error> {
        Ok(ServerCertVerified::assertion())
    }

    fn verify_tls12_signature(
        &self,
        _message: &[u8],
        _cert: &CertificateDer<'_>,
        _dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        Ok(HandshakeSignatureValid::assertion())
    }

    fn verify_tls13_signature(
        &self,
        _message: &[u8],
        _cert: &CertificateDer<'_>,
        _dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        Ok(HandshakeSignatureValid::assertion())
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        rustls::crypto::ring::default_provider()
            .signature_verification_algorithms
            .supported_schemes()
    }
}

async fn https_request(port: u16, request: String) -> (u16, String) {
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let mut config = rustls::ClientConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .expect("protocol versions")
        .dangerous()
        .with_custom_certificate_verifier(Arc::new(AcceptAnyCertificate))
        .with_no_client_auth();
    config.alpn_protocols = vec![b"http/1.1".to_vec()];
    let connector = TlsConnector::from(Arc::new(config));
    let stream = TcpStream::connect(("127.0.0.1", port))
        .await
        .expect("tcp connect");
    let name = ServerName::try_from("127.0.0.1").expect("server name");
    let mut stream = connector
        .connect(name, stream)
        .await
        .expect("tls handshake");
    stream
        .write_all(request.as_bytes())
        .await
        .expect("write request");
    let mut buffer = Vec::new();
    tokio::time::timeout(Duration::from_secs(5), stream.read_to_end(&mut buffer))
        .await
        .expect("response timeout")
        .expect("read response");
    parse_http_response(&String::from_utf8_lossy(&buffer))
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn direct_https_serves_join_state_and_leave() {
    let server = TestServer::start(ServerOptions {
        tls: Some(TlsMaterials {
            cert_pem: include_bytes!("fixtures/test-only.crt").to_vec(),
            key_pem: include_bytes!("fixtures/test-only.key").to_vec(),
        }),
        ..Default::default()
    })
    .await;
    let join_body = serde_json::to_string(&json!({
        "clientId": "tls-integration",
        "code": CODE,
        "profile": profile("TLS"),
    }))
    .unwrap();
    let (status, response) = https_request(
        server.port,
        format!(
            "POST /v1/room/join HTTP/1.1\r\nHost: 127.0.0.1:{}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
            server.port,
            join_body.len(),
            join_body
        ),
    )
    .await;
    assert_eq!(status, 200, "{response}");
    let joined: Value = serde_json::from_str(&response).expect("join json");
    let token = token_of(&joined);
    let version = version_of(&joined);

    let state_body = format!("{{\"since\":{}}}", version - 1);
    let (status, response) = https_request(
        server.port,
        format!(
            "POST /v1/room/state HTTP/1.1\r\nHost: 127.0.0.1:{}\r\nAuthorization: Bearer {}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
            server.port,
            token,
            state_body.len(),
            state_body
        ),
    )
    .await;
    assert_eq!(status, 200, "{response}");
    let state: Value = serde_json::from_str(&response).expect("state json");
    assert_eq!(state["players"].as_array().unwrap().len(), 1);

    let (status, response) = https_request(
        server.port,
        format!(
            "POST /v1/room/leave HTTP/1.1\r\nHost: 127.0.0.1:{}\r\nAuthorization: Bearer {}\r\nContent-Type: application/json\r\nContent-Length: 2\r\nConnection: close\r\n\r\n{{}}",
            server.port, token
        ),
    )
    .await;
    assert_eq!(status, 200, "{response}");
    server.close().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn trust_proxy_uses_forwarded_host_only_when_enabled() {
    let server = TestServer::start(ServerOptions {
        advertised_host: "piggy.example.com".to_string(),
        advertised_port: Some(443),
        trust_proxy: true,
        ..Default::default()
    })
    .await;
    let body = serde_json::to_string(&json!({
        "clientId": "proxy-a",
        "code": CODE,
        "profile": profile("代理"),
    }))
    .unwrap();
    let request = format!(
        "POST /v1/room/join HTTP/1.1\r\nHost: evil.example\r\nX-Forwarded-Host: piggy.example.com\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
        body.len(),
        body
    );
    let (status, response) = raw_request(server.port, request).await;
    assert_eq!(status, 200, "{response}");
    server.close().await;

    let server = TestServer::start(ServerOptions {
        advertised_host: "piggy.example.com".to_string(),
        advertised_port: Some(443),
        trust_proxy: false,
        ..Default::default()
    })
    .await;
    let (status, response) = raw_request(
        server.port,
        format!(
            "POST /v1/room/join HTTP/1.1\r\nHost: evil.example\r\nX-Forwarded-Host: piggy.example.com\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
            body.len(),
            body
        ),
    )
    .await;
    assert_eq!(status, 403, "{response}");
    server.close().await;
}

#[tokio::test]
async fn game_events_flow_and_limits() {
    let server = TestServer::start_default().await;
    let (status, host) = server.join("client-host", "猪猪").await;
    assert_eq!(status, 200);
    let (status, guest) = server.join("client-guest", "团子").await;
    assert_eq!(status, 200);
    assert_eq!(guest["room"]["caps"], json!(["game"]));
    assert_eq!(guest["room"]["authority"], json!("host"));
    let host_token = host["token"].as_str().expect("host token");
    let guest_token = guest["token"].as_str().expect("guest token");
    let host_id = host["playerId"].as_str().expect("host id");
    let guest_id = guest["playerId"].as_str().expect("guest id");

    let (status, sent) = server
        .post_auth(
            "/v1/room/game",
            guest_token,
            &json!({ "seq": 1, "ext": "roulette", "op": "action", "data": { "op": "arm", "from": host_id } }),
        )
        .await;
    assert_eq!(status, 200);
    assert_eq!(sent["ok"], true);
    assert!(sent["eventId"].as_u64().is_some());

    let (status, state) = server
        .post_auth("/v1/room/state", host_token, &json!({ "since": 0 }))
        .await;
    assert_eq!(status, 200);
    let events = state["gameEvents"].as_array().expect("game events");
    assert_eq!(events.len(), 1);
    assert_eq!(events[0]["from"], json!(guest_id));
    assert_eq!(events[0]["ext"], json!("roulette"));
    assert_eq!(events[0]["data"]["from"], json!(host_id));

    let (status, duplicate) = server
        .post_auth(
            "/v1/room/game",
            guest_token,
            &json!({ "seq": 1, "ext": "roulette", "op": "action", "data": {} }),
        )
        .await;
    assert_eq!(status, 200);
    assert_eq!(duplicate["duplicate"], true);

    let (status, _) = server
        .post_auth(
            "/v1/room/game",
            guest_token,
            &json!({ "seq": 0, "ext": "roulette", "op": "action", "data": {} }),
        )
        .await;
    assert_eq!(status, 400);
    let (status, _) = server
        .post_auth(
            "/v1/room/game",
            guest_token,
            &json!({ "seq": 2, "ext": "Roulette!", "op": "action", "data": {} }),
        )
        .await;
    assert_eq!(status, 400);
    let big = json!({ "text": "x".repeat(1600) });
    let (status, _) = server
        .post_auth(
            "/v1/room/game",
            guest_token,
            &json!({ "seq": 2, "ext": "roulette", "op": "action", "data": big }),
        )
        .await;
    assert_eq!(status, 400);
    let oversized: serde_json::Map<String, Value> = (0..10)
        .map(|index| (format!("k{index}"), json!("x".repeat(200))))
        .collect();
    let (status, _) = server
        .post_auth(
            "/v1/room/game",
            guest_token,
            &json!({ "seq": 2, "ext": "roulette", "op": "action", "data": oversized }),
        )
        .await;
    assert_eq!(status, 413);

    let mut limited = false;
    for seq in 2..24 {
        let (status, _) = server
            .post_auth(
                "/v1/room/game",
                guest_token,
                &json!({ "seq": seq, "ext": "roulette", "op": "action", "data": {} }),
            )
            .await;
        if status == 429 {
            limited = true;
            break;
        }
    }
    assert!(limited);
    server.close().await;
}

#[tokio::test]
async fn authority_mode_forwards_actions_and_broadcasts_events() {
    use axum::extract::Json;
    use axum::http::HeaderMap;
    use axum::routing::post;

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("authority listener");
    let address = listener.local_addr().expect("authority address");
    let app = axum::Router::new().route(
        "/v1/game",
        post(|headers: HeaderMap, Json(body): Json<Value>| async move {
            assert_eq!(
                headers.get("x-room-authority").and_then(|value| value.to_str().ok()),
                Some("test-secret-0123456789")
            );
            assert_eq!(body["ext"], json!("roulette"));
            let owner = body["owner"].clone();
            Json(json!({
                "ok": true,
                "events": [
                    { "from": "authority", "ext": "roulette", "op": "snapshot", "data": { "rev": 7, "stage": "choice", "owner": owner } }
                ]
            }))
        }),
    );
    tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });

    let mut options = ServerOptions::default();
    options.authority_url = Some(format!("http://{address}/v1/game"));
    options.authority_secret = Some("test-secret-0123456789".to_string());
    let server = TestServer::start(options).await;
    let (status, host) = server.join("client-host", "猪猪").await;
    assert_eq!(status, 200);
    assert_eq!(host["room"]["authority"], json!("server"));
    let token = host["token"].as_str().expect("token");

    let (status, body) = server
        .post_auth(
            "/v1/room/game",
            token,
            &json!({ "seq": 1, "ext": "roulette", "op": "action", "data": { "op": "arm" } }),
        )
        .await;
    assert_eq!(status, 200);
    assert_eq!(body["ok"], true);
    let (status, state) = server
        .post_auth("/v1/room/state", token, &json!({ "since": 0 }))
        .await;
    assert_eq!(status, 200);
    let events = state["gameEvents"].as_array().expect("events");
    assert_eq!(events.len(), 1);
    assert_eq!(events[0]["from"], json!("authority"));
    assert_eq!(events[0]["op"], json!("snapshot"));
    assert_eq!(events[0]["data"]["rev"], json!(7));
    assert_eq!(
        events[0]["data"]["owner"],
        json!(true),
        "第一位玩家是创建者"
    );

    let (status, guest) = server.join("client-guest", "客猪").await;
    assert_eq!(status, 200);
    let guest_token = guest["token"].as_str().expect("guest token");
    let (status, _) = server
        .post_auth(
            "/v1/room/game",
            guest_token,
            &json!({ "seq": 1, "ext": "roulette", "op": "action", "data": { "op": "arm" } }),
        )
        .await;
    assert_eq!(status, 200);
    let (status, state) = server
        .post_auth("/v1/room/state", token, &json!({ "since": 0 }))
        .await;
    assert_eq!(status, 200);
    let events = state["gameEvents"].as_array().expect("events");
    assert_eq!(
        events.last().expect("guest event")["data"]["owner"],
        json!(false),
        "后加入的玩家不是创建者"
    );

    let (status, duplicate) = server
        .post_auth(
            "/v1/room/game",
            token,
            &json!({ "seq": 1, "ext": "roulette", "op": "action", "data": {} }),
        )
        .await;
    assert_eq!(status, 200);
    assert_eq!(duplicate["duplicate"], true);
    server.close().await;
}

// ---------------------------------------------------------------------------
// M3/M4 网络、身份、审核与 kick/ban 接线
// ---------------------------------------------------------------------------

fn admin_service(server: &TestServer) -> AdminService {
    AdminService::new(
        server.config().clone(),
        server.moderation().clone(),
        server.audit().clone(),
        Arc::new(RoomAdmin::new(
            server.handle.room(),
            Some(server.audit().clone()),
        )),
        None,
        server.dir().join("admin.sock"),
    )
}

async fn spawn_state_poll(
    server: &TestServer,
    token: &str,
    since: u64,
) -> tokio::task::JoinHandle<(u16, Value)> {
    let client = server.client.clone();
    let url = format!("{}/v1/room/state", server.base);
    let token = token.to_string();
    tokio::spawn(async move {
        let response = client
            .post(url)
            .header("authorization", format!("Bearer {token}"))
            .json(&json!({ "since": since }))
            .send()
            .await
            .expect("poll request");
        (
            response.status().as_u16(),
            response.json::<Value>().await.expect("poll body"),
        )
    })
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn capabilities_reports_protocol_and_old_join_still_works() {
    let server = TestServer::start_default().await;
    let (status, headers, body) = server.get("/v1/room/capabilities").await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(body["ok"], true);
    assert_eq!(body["protocol"], 2);
    assert_eq!(
        body["features"],
        json!(["identity", "moderation", "game", "care"])
    );
    assert!(headers
        .get("content-type")
        .and_then(|value| value.to_str().ok())
        .unwrap_or("")
        .starts_with("application/json"));

    let (status, joined) = server.join("cap-old", "老客户端").await;
    assert_eq!(status, 200, "{joined}");
    assert_eq!(joined["room"]["protocol"], 2);
    assert_eq!(joined["room"]["caps"], json!(["game"]));
    server.close().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn identity_join_validates_and_does_not_change_profile() {
    let server = TestServer::start_managed("identity", |_| {}).await;
    let (status, old) = server.join("id-old", "老客户端").await;
    assert_eq!(status, 200, "{old}");

    let machine = "MC-AAAA-BBBB-CCCC";
    let (status, joined) = server
        .join_with_identity(
            "id-new",
            "新客户端",
            Some(soft_identity("install-00000001", machine)),
        )
        .await;
    assert_eq!(status, 200, "{joined}");
    let players = joined["players"].as_array().expect("players");
    let last = players.last().expect("last player");
    assert_eq!(last["name"], "新客户端");
    assert!(last.get("identity").is_none(), "公开玩家不能暴露 identity");
    assert!(last.get("machineCode").is_none());

    let (status, invalid) = server
        .join_with_identity(
            "id-bad-missing",
            "坏身份",
            Some(json!({"v": 1, "installId": "install-00000002"})),
        )
        .await;
    assert_eq!(status, 400);
    assert_error(&invalid, "identity-invalid");

    let (status, invalid) = server
        .join_with_identity(
            "id-bad-unknown",
            "坏身份",
            Some(json!({
                "v": 1,
                "installId": "install-00000003",
                "machineCode": machine,
                "proof": "x"
            })),
        )
        .await;
    assert_eq!(status, 400);
    assert_error(&invalid, "identity-invalid");

    let (status, invalid) = server
        .join_with_identity(
            "id-bad-version",
            "坏身份",
            Some(json!({
                "v": 2,
                "installId": "install-00000004",
                "machineCode": machine
            })),
        )
        .await;
    assert_eq!(status, 400);
    assert_error(&invalid, "identity-invalid");

    let _ = server.moderation();
    server.close().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn whitelist_enforce_soft_machine_and_player_requirement() {
    let machine = "MC-AAAA-BBBB-CCCC";
    let server = TestServer::start_managed("whitelist", |config| {
        config.moderation.whitelist = WhitelistMode::Enforce;
        config.moderation.whitelist_match = WhitelistMatch::Machine;
    })
    .await;
    server
        .moderation()
        .whitelist_add(NewWhitelistEntry {
            machine_code: Some(machine.to_string()),
            name: Some("小明".to_string()),
            ..Default::default()
        })
        .expect("whitelist");

    let (status, joined) = server
        .join_with_identity(
            "white-ok",
            "白名单",
            Some(soft_identity("install-00000010", machine)),
        )
        .await;
    assert_eq!(status, 200, "{joined}");

    let (status, denied) = server
        .join_with_identity(
            "white-no",
            "陌生人",
            Some(soft_identity("install-00000011", "MC-9999-8888-7777")),
        )
        .await;
    assert_eq!(status, 403);
    assert_error(&denied, "not-whitelisted");
    assert_eq!(denied["identityHint"]["machineCode"], "MC-9999-8888-7777");

    let (status, old) = server.join("white-old", "老客户端").await;
    assert_eq!(status, 403);
    assert_error(&old, "not-whitelisted");

    // 要求 playerKey 时，老客户端没有 signed 身份，提示升级。
    {
        let mut config = server.config().write().expect("config");
        config.moderation.whitelist_match = WhitelistMatch::Player;
    }
    let (status, old) = server.join("white-old-signed", "老客户端").await;
    assert_eq!(status, 403);
    assert_error(&old, "version-too-old");

    let player_key = "ed25519:AbCdEf";
    server
        .moderation()
        .whitelist_add(NewWhitelistEntry {
            player_key: Some(player_key.to_string()),
            ..Default::default()
        })
        .expect("whitelist player");
    let mut identity = soft_identity("install-00000012", machine);
    identity["playerKey"] = json!(player_key);
    let (status, joined) = server
        .join_with_identity("white-player", "签名位", Some(identity))
        .await;
    assert_eq!(status, 200, "{joined}");
    server.close().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn bans_cover_machine_pig_install_player_and_beat_whitelist() {
    let machine = "MC-AAAA-BBBB-CCCC";
    let install = "install-00000020";
    let pig = "pig-banned";
    let player_key = "ed25519:AbCdEf";
    let server = TestServer::start_managed("bans", |config| {
        config.moderation.whitelist = WhitelistMode::Enforce;
        config.moderation.whitelist_match = WhitelistMatch::Machine;
    })
    .await;
    server
        .moderation()
        .whitelist_add(NewWhitelistEntry {
            machine_code: Some(machine.to_string()),
            ..Default::default()
        })
        .expect("whitelist");

    let identity = json!({
        "v": 1,
        "installId": install,
        "machineCode": machine,
        "pigId": pig,
        "playerKey": player_key,
    });
    server
        .moderation()
        .add_ban(NewBan {
            kind: BanKind::Machine,
            value: machine.to_string(),
            reason: "测试机器码".to_string(),
            expires_at: None,
            created_by: None,
            note: None,
        })
        .expect("machine ban");
    let (status, body) = join_with_identity_value(&server, "ban-machine", "被封", &identity).await;
    assert_eq!(status, 403);
    assert_error(&body, "banned-machine");
    server
        .moderation()
        .remove_ban(BanKind::Machine, machine)
        .expect("unban machine");
    let (status, body) =
        join_with_identity_value(&server, "ban-machine-ok", "被封", &identity).await;
    assert_eq!(status, 200, "{body}");

    server
        .moderation()
        .add_ban(NewBan {
            kind: BanKind::Pig,
            value: pig.to_string(),
            reason: "测试猪 ID".to_string(),
            expires_at: None,
            created_by: None,
            note: None,
        })
        .expect("pig ban");
    let (status, body) = join_with_identity_value(&server, "ban-pig", "被封", &identity).await;
    assert_eq!(status, 403);
    assert_error(&body, "banned-player");
    server
        .moderation()
        .remove_ban(BanKind::Pig, pig)
        .expect("unban pig");
    assert_eq!(
        join_with_identity_value(&server, "ban-pig-ok", "被封", &identity)
            .await
            .0,
        200
    );

    server
        .moderation()
        .add_ban(NewBan {
            kind: BanKind::Install,
            value: install.to_string(),
            reason: "测试安装 ID".to_string(),
            expires_at: None,
            created_by: None,
            note: None,
        })
        .expect("install ban");
    let (status, body) = join_with_identity_value(&server, "ban-install", "被封", &identity).await;
    assert_eq!(status, 403);
    assert_error(&body, "banned-player");
    server
        .moderation()
        .remove_ban(BanKind::Install, install)
        .expect("unban install");
    assert_eq!(
        join_with_identity_value(&server, "ban-install-ok", "被封", &identity)
            .await
            .0,
        200
    );

    server
        .moderation()
        .add_ban(NewBan {
            kind: BanKind::Player,
            value: player_key.to_string(),
            reason: "测试 playerKey".to_string(),
            expires_at: None,
            created_by: None,
            note: None,
        })
        .expect("player ban");
    let (status, body) = join_with_identity_value(&server, "ban-player", "被封", &identity).await;
    assert_eq!(status, 403);
    assert_error(&body, "banned-player");
    server
        .moderation()
        .remove_ban(BanKind::Player, player_key)
        .expect("unban player");
    assert_eq!(
        join_with_identity_value(&server, "ban-player-ok", "被封", &identity)
            .await
            .0,
        200
    );
    server.close().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn forwarded_for_is_only_trusted_from_trusted_proxy() {
    let banned_ip = "203.0.113.7";
    let trusted = TestServer::start_managed("xff-trusted", |config| {
        config.server.trusted_proxies = vec!["127.0.0.1/32".to_string()];
    })
    .await;
    trusted
        .moderation()
        .add_ban(NewBan {
            kind: BanKind::Ip,
            value: banned_ip.to_string(),
            reason: "测试 IP".to_string(),
            expires_at: None,
            created_by: None,
            note: None,
        })
        .expect("ip ban");
    let body = json!({
        "clientId": "xff-trusted-client",
        "code": CODE,
        "profile": profile("XFF"),
    })
    .to_string();
    let (status, text) = raw_request(
        trusted.port,
        raw_json_request(
            trusted.port,
            &format!("X-Forwarded-For: {banned_ip}\r\n"),
            &body,
        ),
    )
    .await;
    assert_eq!(status, 403, "{text}");
    assert!(text.contains("banned-ip"), "{text}");
    trusted.close().await;

    let untrusted = TestServer::start_managed("xff-untrusted", |_| {}).await;
    untrusted
        .moderation()
        .add_ban(NewBan {
            kind: BanKind::Ip,
            value: banned_ip.to_string(),
            reason: "测试 IP".to_string(),
            expires_at: None,
            created_by: None,
            note: None,
        })
        .expect("ip ban");
    let body = json!({
        "clientId": "xff-untrusted-client",
        "code": CODE,
        "profile": profile("XFF"),
    })
    .to_string();
    let (status, text) = raw_request(
        untrusted.port,
        raw_json_request(
            untrusted.port,
            &format!("X-Forwarded-For: {banned_ip}\r\n"),
            &body,
        ),
    )
    .await;
    assert_eq!(status, 200, "非 trusted 对端的 XFF 必须被忽略：{text}");
    untrusted.close().await;

    let host = TestServer::start_managed("xfh-untrusted", |config| {
        config.server.trusted_proxies = vec!["10.0.0.0/8".to_string()];
    })
    .await;
    let body = json!({
        "clientId": "xfh-client",
        "code": CODE,
        "profile": profile("XFH"),
    })
    .to_string();
    let request = format!(
        "POST /v1/room/join HTTP/1.1\r\nHost: evil.example\r\nX-Forwarded-Host: 127.0.0.1:{}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
        host.port,
        body.len(),
        body
    );
    let (status, text) = raw_request(host.port, request).await;
    assert_eq!(status, 403, "非 trusted 对端的 XFH 不能被采信：{text}");
    host.close().await;

    let host = TestServer::start_managed("xfh-trusted", |config| {
        config.server.trusted_proxies = vec!["127.0.0.1/32".to_string()];
    })
    .await;
    let body = json!({
        "clientId": "xfh-trusted-client",
        "code": CODE,
        "profile": profile("XFH"),
    })
    .to_string();
    let request = format!(
        "POST /v1/room/join HTTP/1.1\r\nHost: evil.example\r\nX-Forwarded-Host: 127.0.0.1:{}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
        host.port,
        body.len(),
        body
    );
    let (status, text) = raw_request(host.port, request).await;
    assert_eq!(status, 200, "trusted 对端的 XFH 应被采信：{text}");
    host.close().await;

    let invalid = TestServer::start_managed("xff-invalid-audit", |config| {
        config.server.trusted_proxies = vec!["127.0.0.1/32".to_string()];
    })
    .await;
    let body = json!({
        "clientId": "xff-invalid-client",
        "code": CODE,
        "profile": profile("XFF"),
    })
    .to_string();
    let (status, text) = raw_request(
        invalid.port,
        raw_json_request(invalid.port, "X-Forwarded-For: not-an-ip\r\n", &body),
    )
    .await;
    assert_eq!(status, 200, "非法 XFF 回退 peer：{text}");
    let audit = std::fs::read_to_string(invalid.audit().path()).expect("audit");
    assert!(
        audit.contains("\"event\":\"proxy_header_invalid\""),
        "{audit}"
    );
    invalid.close().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn join_rate_limit_returns_429_retry_after_and_audits() {
    let server = TestServer::start_managed("join-limit", |config| {
        config.limits.join_per_ip_per_min = 2;
        config.limits.join_global_per_min = 100;
        config.limits.join_failures_before_backoff = 100;
    })
    .await;
    let mut last = None;
    for index in 0..3 {
        let (status, headers, body) = server
            .post_with_headers(
                "/v1/room/join",
                &json!({
                    "clientId": format!("limit-{index}"),
                    "code": "AAAA",
                    "profile": profile("限流"),
                }),
            )
            .await;
        if index < 2 {
            assert_eq!(status, 401);
            assert_error(&body, "room-code-invalid");
        } else {
            assert_eq!(status, 429);
            assert_error(&body, "rate-limited");
            let retry = headers
                .get("retry-after")
                .and_then(|value| value.to_str().ok())
                .and_then(|value| value.parse::<u64>().ok())
                .expect("Retry-After");
            assert!(retry >= 1);
        }
        last = Some(body);
    }
    let body = last.expect("last");
    assert_eq!(body["reason"], "rate-limited");
    let audit = std::fs::read_to_string(server.audit().path()).expect("audit");
    assert!(audit.contains("\"event\":\"rate_limit\""), "{audit}");
    server.close().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn join_failure_backoff_blocks_next_attempt() {
    let server = TestServer::start_managed("join-backoff", |config| {
        config.limits.join_per_ip_per_min = 100;
        config.limits.join_global_per_min = 100;
        config.limits.join_failures_before_backoff = 2;
    })
    .await;
    for index in 0..2 {
        let (status, body) = server
            .post(
                "/v1/room/join",
                &json!({
                    "clientId": format!("backoff-{index}"),
                    "code": "AAAA",
                    "profile": profile("退避"),
                }),
            )
            .await;
        assert_eq!(status, 401, "{body}");
    }
    let (status, headers, body) = server
        .post_with_headers(
            "/v1/room/join",
            &json!({
                "clientId": "backoff-ok",
                "code": CODE,
                "profile": profile("退避"),
            }),
        )
        .await;
    assert_eq!(status, 429, "{body}");
    assert_error(&body, "rate-limited");
    assert!(headers.get("retry-after").is_some());
    server.close().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn global_join_limit_uses_client_ip() {
    let server = TestServer::start_managed("join-global", |config| {
        config.server.trusted_proxies = vec!["127.0.0.1/32".to_string()];
        config.limits.join_per_ip_per_min = 100;
        config.limits.join_global_per_min = 2;
        config.limits.join_failures_before_backoff = 100;
    })
    .await;
    for (index, ip) in ["203.0.113.1", "203.0.113.2", "203.0.113.3"]
        .iter()
        .enumerate()
    {
        let body = json!({
            "clientId": format!("global-{index}"),
            "code": "AAAA",
            "profile": profile("全局"),
        })
        .to_string();
        let (status, text) = raw_request(
            server.port,
            raw_json_request(server.port, &format!("X-Forwarded-For: {ip}\r\n"), &body),
        )
        .await;
        if index < 2 {
            assert_eq!(status, 401, "{text}");
        } else {
            assert_eq!(status, 429, "{text}");
            assert!(text.contains("rate-limited"), "{text}");
        }
    }
    server.close().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn room_capacity_and_idle_timeout_come_from_config() {
    let server = TestServer::start_managed("room-limits", |config| {
        config.room.max_players = 2;
        config.room.idle_timeout_secs = 1;
    })
    .await;
    let (status, first) = server.join("capacity-a", "甲").await;
    assert_eq!(status, 200);
    assert_eq!(server.join("capacity-b", "乙").await.0, 200);
    let (status, full) = server.join("capacity-c", "丙").await;
    assert_eq!(status, 429);
    assert_error(&full, "room-full");
    assert_eq!(server.handle.room().player_count(), 2);

    tokio::time::sleep(Duration::from_millis(1_200)).await;
    let token = token_of(&first);
    let (status, expired) = server
        .post_auth("/v1/room/state", &token, &json!({ "since": 1 }))
        .await;
    assert_eq!(status, 401);
    assert_error(&expired, "session-expired");
    server.close().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn kick_removes_player_and_closes_long_poll_with_410() {
    let server = TestServer::start_managed("kick", |_| {}).await;
    let (status, a) = server
        .join_with_identity(
            "kick-a",
            "甲",
            Some(soft_identity("install-00000030", "MC-AAAA-0000-0001")),
        )
        .await;
    assert_eq!(status, 200);
    let (status, b) = server
        .join_with_identity(
            "kick-b",
            "乙",
            Some(soft_identity("install-00000031", "MC-BBBB-0000-0002")),
        )
        .await;
    assert_eq!(status, 200);
    let token_a = token_of(&a);
    let token_b = token_of(&b);
    let since_b = version_of(&b);
    let poll = spawn_state_poll(&server, &token_b, since_b).await;
    tokio::time::sleep(Duration::from_millis(200)).await;

    let report = server.handle.room().kick(
        &KickFilter {
            machine_code: Some("MC-BBBB-0000-0002".to_string()),
            ..Default::default()
        },
        "kicked",
    );
    assert_eq!(report.matched, 1);
    assert!(!report.already_left);
    let (status, body) = tokio::time::timeout(Duration::from_secs(5), poll)
        .await
        .expect("poll wake")
        .expect("poll task");
    assert_eq!(status, 410);
    assert_error(&body, "kicked");

    let (status, _) = server
        .post_auth(
            "/v1/room/update",
            &token_b,
            &json!({"rev": 1, "x": 0.5, "y": 0.2, "facing": 1, "emote": "", "targetId": ""}),
        )
        .await;
    assert_eq!(status, 401);
    assert_eq!(server.handle.room().player_count(), 1);
    let (status, _) = server
        .post_auth("/v1/room/state", &token_a, &json!({"since": 1}))
        .await;
    assert_eq!(status, 200);
    server.close().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn admin_kick_ban_removes_session_and_unban_allows_rejoin() {
    let machine = "MC-DDDD-1111-2222";
    let server = TestServer::start_managed("admin-kick-ban", |_| {}).await;
    let (status, joined) = server
        .join_with_identity(
            "admin-target",
            "目标",
            Some(soft_identity("install-00000040", machine)),
        )
        .await;
    assert_eq!(status, 200);
    let token = token_of(&joined);
    let since = version_of(&joined);
    let poll = spawn_state_poll(&server, &token, since).await;
    tokio::time::sleep(Duration::from_millis(200)).await;

    let admin = admin_service(&server);
    let response = admin.handle_value(
        json!({
            "id": 1,
            "cmd": "kick",
            "machineCode": machine,
            "reason": "grief",
            "ban": true,
        }),
        None,
    );
    assert_eq!(response["ok"], true, "{response}");
    assert_eq!(response["data"]["matched"], 1);
    assert_eq!(response["data"]["banned"]["type"], "machine");

    let (status, body) = tokio::time::timeout(Duration::from_secs(5), poll)
        .await
        .expect("poll wake")
        .expect("poll task");
    assert_eq!(status, 410);
    assert_error(&body, "kicked");

    let (status, denied) = server
        .join_with_identity(
            "admin-target-rejoin",
            "目标",
            Some(soft_identity("install-00000041", machine)),
        )
        .await;
    assert_eq!(status, 403);
    assert_error(&denied, "banned-machine");

    let response = admin.handle_value(
        json!({
            "id": 2,
            "cmd": "unban",
            "type": "machine",
            "value": machine,
        }),
        None,
    );
    assert_eq!(response["ok"], true, "{response}");
    assert_eq!(response["data"]["removed"], true);

    let (status, joined) = server
        .join_with_identity(
            "admin-target-after-unban",
            "目标",
            Some(soft_identity("install-00000042", machine)),
        )
        .await;
    assert_eq!(status, 200, "{joined}");

    let audit = std::fs::read_to_string(server.audit().path()).expect("audit");
    assert!(audit.contains("\"event\":\"kick\""), "{audit}");
    assert!(audit.contains("\"event\":\"ban\""), "{audit}");
    assert!(audit.contains("\"event\":\"leave\""), "{audit}");
    server.close().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn ban_online_player_closes_poll_with_410_banned() {
    let machine = "MC-EEEE-3333-4444";
    let server = TestServer::start_managed("ban-online", |_| {}).await;
    let (status, joined) = server
        .join_with_identity(
            "ban-online-target",
            "目标",
            Some(soft_identity("install-00000050", machine)),
        )
        .await;
    assert_eq!(status, 200);
    let token = token_of(&joined);
    let since = version_of(&joined);
    let poll = spawn_state_poll(&server, &token, since).await;
    tokio::time::sleep(Duration::from_millis(200)).await;

    let admin = admin_service(&server);
    let response = admin.handle_value(
        json!({
            "id": 1,
            "cmd": "ban",
            "type": "machine",
            "value": machine,
            "reason": "破坏房间",
        }),
        None,
    );
    assert_eq!(response["ok"], true, "{response}");
    assert_eq!(response["data"]["kicked"], 1);

    let (status, body) = tokio::time::timeout(Duration::from_secs(5), poll)
        .await
        .expect("poll wake")
        .expect("poll task");
    assert_eq!(status, 410);
    assert_error(&body, "banned");

    let (status, denied) = server
        .join_with_identity(
            "ban-online-rejoin",
            "目标",
            Some(soft_identity("install-00000051", machine)),
        )
        .await;
    assert_eq!(status, 403);
    assert_error(&denied, "banned-machine");

    admin.handle_value(
        json!({"id": 2, "cmd": "unban", "type": "machine", "value": machine}),
        None,
    );
    let (status, _) = server
        .join_with_identity(
            "ban-online-after-unban",
            "目标",
            Some(soft_identity("install-00000052", machine)),
        )
        .await;
    assert_eq!(status, 200);
    server.close().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn temporary_ban_expires_without_unban() {
    let machine = "MC-FFFF-5555-6666";
    let server = TestServer::start_managed("temp-ban", |_| {}).await;
    server
        .moderation()
        .add_ban(NewBan {
            kind: BanKind::Machine,
            value: machine.to_string(),
            reason: "临时封禁".to_string(),
            expires_at: Some(format_timestamp(now_ms() + 1_000)),
            created_by: None,
            note: None,
        })
        .expect("temp ban");

    let (status, denied) = server
        .join_with_identity(
            "temp-ban-1",
            "临时",
            Some(soft_identity("install-00000060", machine)),
        )
        .await;
    assert_eq!(status, 403);
    assert_error(&denied, "banned-machine");

    tokio::time::sleep(Duration::from_millis(1_200)).await;
    let (status, joined) = server
        .join_with_identity(
            "temp-ban-2",
            "临时",
            Some(soft_identity("install-00000061", machine)),
        )
        .await;
    assert_eq!(status, 200, "{joined}");
    server.close().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn audit_records_join_leave_auth_fail_and_rate_limit() {
    let server = TestServer::start_managed("audit-events", |config| {
        config.limits.join_per_ip_per_min = 2;
        config.limits.join_global_per_min = 100;
        config.limits.join_failures_before_backoff = 100;
    })
    .await;
    let (status, joined) = server.join("audit-a", "审计").await;
    assert_eq!(status, 200);
    let token = token_of(&joined);
    let (status, _) = server.post_auth("/v1/room/leave", &token, &json!({})).await;
    assert_eq!(status, 200);

    let (status, _) = server
        .post_auth("/v1/room/state", &"a".repeat(64), &json!({ "since": 1 }))
        .await;
    assert_eq!(status, 401);

    // 第一次 join 已用掉 1 个窗口配额；再打两次错误 join 触发第 3 次 429。
    for index in 0..2 {
        let (status, body) = server
            .post(
                "/v1/room/join",
                &json!({
                    "clientId": format!("audit-rate-{index}"),
                    "code": "AAAA",
                    "profile": profile("审计"),
                }),
            )
            .await;
        if index == 0 {
            assert_eq!(status, 401, "{body}");
        } else {
            assert_eq!(status, 429, "{body}");
        }
    }

    let audit = std::fs::read_to_string(server.audit().path()).expect("audit");
    assert!(audit.contains("\"event\":\"join\""), "{audit}");
    assert!(audit.contains("\"event\":\"leave\""), "{audit}");
    assert!(audit.contains("\"event\":\"auth_fail\""), "{audit}");
    assert!(audit.contains("\"event\":\"rate_limit\""), "{audit}");
    assert!(!audit.contains("\"token\""), "审计不能包含 token：{audit}");
    server.close().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn admin_players_verbose_exposes_soft_identity() {
    let machine = "MC-1212-3434-5656";
    let server = TestServer::start_managed("admin-players", |_| {}).await;
    let (status, _) = server
        .join_with_identity(
            "players-a",
            "玩家",
            Some(soft_identity("install-00000070", machine)),
        )
        .await;
    assert_eq!(status, 200);
    let admin = admin_service(&server);
    let response = admin.handle_value(json!({"id": 1, "cmd": "players", "verbose": true}), None);
    assert_eq!(response["ok"], true, "{response}");
    let player = &response["data"]["players"][0];
    assert_eq!(player["machineCode"], machine);
    assert_eq!(player["pigId"], "pig-test");
    assert_eq!(player["installId"], "install-00000070");
    assert_eq!(player["clientIp"], "127.0.0.1");
    assert!(player["joinedAt"]
        .as_str()
        .expect("joinedAt")
        .ends_with('Z'));
    server.close().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn admin_kick_by_player_id_is_idempotent() {
    let server = TestServer::start_managed("admin-kick-idempotent", |_| {}).await;
    let (status, joined) = server.join("kick-idem", "玩家").await;
    assert_eq!(status, 200);
    let player_id = player_id_of(&joined);
    let admin = admin_service(&server);
    let response = admin.handle_value(
        json!({"id": 1, "cmd": "kick", "playerId": player_id, "reason": "spam"}),
        None,
    );
    assert_eq!(response["ok"], true, "{response}");
    assert_eq!(response["data"]["matched"], 1);

    let response = admin.handle_value(
        json!({"id": 2, "cmd": "kick", "playerId": player_id, "reason": "spam"}),
        None,
    );
    assert_eq!(response["ok"], true, "{response}");
    assert_eq!(response["data"]["matched"], 0);
    assert_eq!(response["data"]["alreadyLeft"], true);
    assert_eq!(server.handle.room().player_count(), 0);
    server.close().await;
}
