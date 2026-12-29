//! S-19.1 語音服務節點：管理 API、節點池的選擇與容錯、健康探測、服務清單。

use crate::common;

use std::{
    sync::{
        Arc,
        atomic::{AtomicU16, AtomicUsize, Ordering},
    },
    time::{Duration, Instant},
};

use axum::{Router, body::Bytes, extract::State, http::StatusCode, routing::any};
use common::*;
use serde_json::{Value, json};
use socrates_chat_backend::{
    AppState, app,
    config::Config,
    voice::nodes::{FAILURES_TO_DEGRADE, NodeId},
    voice::orchestrator::{RealtimeAsr, RealtimeTts},
    voice::service_nodes::{ENV_ASR, ENV_TTS, Kind, PooledAsr, PooledTts},
};
use sqlx::PgPool;
use uuid::Uuid;

const NODES: &str = "/api/admin/voice-service-nodes";

struct Rig {
    app: Router,
    state: AppState,
}

fn rig(pool: PgPool, config: Config) -> Rig {
    register_fixture_pool(&pool);
    let state = AppState::new(pool, config, Arc::new(FakeIdentity), FakeAi::with(vec![]));
    Rig {
        app: app(state.clone()),
        state,
    }
}

async fn add(r: &Rig, admin: &str, name: &str, kind: &str, url: &str) -> Value {
    let res = send(
        &r.app,
        json_req(
            "POST",
            NODES,
            Some(admin),
            Some(json!({"name": name, "kind": kind, "url": url})),
        ),
    )
    .await;
    assert_eq!(res.status(), StatusCode::CREATED);
    json_body(res).await
}

async fn patch(r: &Rig, admin: &str, id: &str, body: Value) -> StatusCode {
    send(
        &r.app,
        json_req("PATCH", &format!("{NODES}/{id}"), Some(admin), Some(body)),
    )
    .await
    .status()
}

async fn create_status(r: &Rig, admin: &str, body: Value) -> (StatusCode, Value) {
    let res = send(&r.app, json_req("POST", NODES, Some(admin), Some(body))).await;
    (res.status(), json_body(res).await)
}

fn db_id(node: &Value) -> NodeId {
    NodeId::Db(node["id"].as_str().unwrap().parse().unwrap())
}

// ---------- 管理 API ----------

#[sqlx::test]
async fn only_admins_can_use_the_service_node_api(pool: PgPool) {
    let r = rig(pool, test_config());
    let a = seed_actors(&r.app).await;
    let fake = Uuid::new_v4();
    let body = json!({"name": "n", "kind": "tts", "url": "http://10.0.0.5:8100/v1"});
    let calls = [
        ("GET", NODES.to_string(), None),
        ("POST", NODES.to_string(), Some(body)),
        ("PATCH", format!("{NODES}/{fake}"), Some(json!({}))),
        ("DELETE", format!("{NODES}/{fake}"), None),
    ];
    for (method, path, body) in calls {
        let status =
            |cookie: Option<&str>| send(&r.app, json_req(method, &path, cookie, body.clone()));
        assert_eq!(
            status(None).await.status(),
            StatusCode::UNAUTHORIZED,
            "{path}"
        );
        for cookie in [&a.student, &a.teacher] {
            assert_eq!(
                status(Some(cookie)).await.status(),
                StatusCode::FORBIDDEN,
                "{method} {path}"
            );
        }
    }
    let ok = send(&r.app, get(NODES, Some(&a.admin))).await;
    assert_eq!(ok.status(), StatusCode::OK);
}

#[sqlx::test]
async fn node_urls_are_stored_in_their_normalized_form(pool: PgPool) {
    let r = rig(pool, test_config());
    let a = seed_actors(&r.app).await;
    for (i, (kind, raw, stored)) in [
        ("asr", "HTTP://10.0.0.5:8101/v1", "http://10.0.0.5:8101/v1"),
        ("tts", "Https://Tts.Internal/v1", "https://tts.internal/v1"),
        ("tts", "http:localhost/v1", "http://localhost/v1"),
        ("asr", r"http:\\localhost\v1", "http://localhost/v1"),
        (
            "session",
            "HTTP://100.64.0.5:8300",
            "http://100.64.0.5:8300/",
        ),
    ]
    .into_iter()
    .enumerate()
    {
        let created = add(&r, &a.admin, &format!("new{i}"), kind, raw).await;
        assert_eq!(created["url"], stored, "{raw}");

        let other = add(&r, &a.admin, &format!("old{i}"), kind, "https://h/v1").await;
        let id = other["id"].as_str().unwrap();
        let res = send(
            &r.app,
            json_req(
                "PATCH",
                &format!("{NODES}/{id}"),
                Some(&a.admin),
                Some(json!({"url": raw})),
            ),
        )
        .await;
        assert_eq!(res.status(), StatusCode::OK, "{raw}");
        assert_eq!(json_body(res).await["url"], stored, "{raw}");
    }
}

#[sqlx::test]
async fn a_node_can_be_added_edited_and_removed(pool: PgPool) {
    let r = rig(pool, test_config());
    let a = seed_actors(&r.app).await;
    let created = add(&r, &a.admin, "gpu", "tts", " http://10.0.0.5:8100/v1 ").await;
    assert_eq!(created["name"], "gpu");
    assert_eq!(created["kind"], "tts");
    assert_eq!(created["url"], "http://10.0.0.5:8100/v1");
    assert_eq!(created["status"], "active");
    assert_eq!(created["read_only"], false);
    let id = created["id"].as_str().unwrap();

    assert_eq!(
        patch(
            &r,
            &a.admin,
            id,
            json!({"name": "gpu2", "url": "https://tts.internal/v1", "status": "draining"})
        )
        .await,
        StatusCode::OK
    );
    let listed = json_body(send(&r.app, get(NODES, Some(&a.admin))).await).await;
    let node = &listed.as_array().unwrap()[0];
    assert_eq!(node["name"], "gpu2");
    assert_eq!(node["url"], "https://tts.internal/v1");
    assert_eq!(node["status"], "draining");
    assert_eq!(node["kind"], "tts", "kind never changes");

    let removed = send(
        &r.app,
        json_req("DELETE", &format!("{NODES}/{id}"), Some(&a.admin), None),
    )
    .await;
    assert_eq!(removed.status(), StatusCode::NO_CONTENT);
    let listed = json_body(send(&r.app, get(NODES, Some(&a.admin))).await).await;
    assert_eq!(listed, json!([]));
    for method in ["PATCH", "DELETE"] {
        let res = send(
            &r.app,
            json_req(
                method,
                &format!("{NODES}/{id}"),
                Some(&a.admin),
                Some(json!({})),
            ),
        )
        .await;
        assert_eq!(res.status(), StatusCode::NOT_FOUND, "{method}");
    }
}

#[sqlx::test]
async fn env_nodes_are_listed_read_only_and_names_are_reserved(pool: PgPool) {
    let mut config = test_config();
    config.voice_direct.asr_url = Some("http://10.0.0.7:8101/v1".into());
    config.voice_direct.tts_url = Some("http://10.0.0.7:8100/v1".into());
    let r = rig(pool, config);
    let a = seed_actors(&r.app).await;
    add(&r, &a.admin, "extra", "asr", "http://10.0.0.8:8101/v1").await;
    let listed = json_body(send(&r.app, get(NODES, Some(&a.admin))).await).await;
    let nodes = listed.as_array().unwrap();
    assert_eq!(nodes.len(), 3);
    let env: Vec<_> = nodes.iter().filter(|n| n["read_only"] == true).collect();
    assert_eq!(env.len(), 2);
    let mut ids: Vec<_> = env.iter().map(|n| n["id"].as_str().unwrap()).collect();
    ids.sort_unstable();
    assert_eq!(ids, [ENV_ASR, ENV_TTS]);

    for reserved in ["env", ENV_ASR, ENV_TTS] {
        let (status, body) = create_status(
            &r,
            &a.admin,
            json!({"name": reserved, "kind": "tts", "url": "http://10.0.0.5/v1"}),
        )
        .await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{reserved}");
        assert_eq!(body["error"]["code"], "invalid_name");
    }
    // 環境節點不是資料庫的列：用它的 id 改或刪都是找不到
    let res = send(
        &r.app,
        json_req(
            "DELETE",
            &format!("{NODES}/{ENV_TTS}"),
            Some(&a.admin),
            None,
        ),
    )
    .await;
    assert!(res.status().is_client_error());
}

#[sqlx::test]
async fn bad_input_is_rejected_with_a_code(pool: PgPool) {
    let r = rig(pool, test_config());
    let a = seed_actors(&r.app).await;
    let cases = [
        (
            json!({"name": "  ", "kind": "asr", "url": "http://10.0.0.5/v1"}),
            "invalid_name",
        ),
        (
            json!({"name": "x".repeat(101), "kind": "asr", "url": "http://10.0.0.5/v1"}),
            "invalid_name",
        ),
        (
            json!({"name": "a\nb", "kind": "asr", "url": "http://10.0.0.5/v1"}),
            "invalid_name",
        ),
        (
            json!({"name": "n", "kind": "llm", "url": "http://10.0.0.5/v1"}),
            "invalid_kind",
        ),
        (
            json!({"name": "n", "kind": "asr", "url": "ws://10.0.0.5/v1"}),
            "invalid_service_url",
        ),
        (
            json!({"name": "n", "kind": "asr", "url": "not a url"}),
            "invalid_service_url",
        ),
        (
            json!({"name": "n", "kind": "asr", "url": "http://user:pw@10.0.0.5/v1"}),
            "invalid_service_url",
        ),
        (
            json!({"name": "n", "kind": "asr", "url": "http://8.8.8.8/v1"}),
            "service_url_not_internal",
        ),
        (
            json!({"name": "n", "kind": "asr", "url": "https://example.com/v1"}),
            "service_url_not_internal",
        ),
        (
            json!({"name": "n", "kind": "asr", "url": "http://134744072/v1"}),
            "service_url_not_internal",
        ),
    ];
    for (body, code) in cases {
        let (status, got) = create_status(&r, &a.admin, body.clone()).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
        assert_eq!(got["error"]["code"], code, "{body}");
    }
    let (status, got) = create_status(&r, &a.admin, json!({"name": "n"})).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(got["error"]["code"], "invalid_request");

    // 內網寫法：私有、迴路、tailnet、單一標籤、.ts.net
    for (i, url) in [
        "http://10.0.0.5/v1",
        "http://127.0.0.1:8100/v1",
        "http://100.126.176.102:8201/v1",
        "http://cascade-whisper:8101/v1",
        "https://raynb.tail5fc9fe.ts.net/v1",
    ]
    .into_iter()
    .enumerate()
    {
        add(&r, &a.admin, &format!("ok{i}"), "asr", url).await;
    }

    let node = add(&r, &a.admin, "dup", "tts", "http://10.0.0.5:8100/v1").await;
    let (status, got) = create_status(
        &r,
        &a.admin,
        json!({"name": "dup", "kind": "asr", "url": "http://10.0.0.5:8101/v1"}),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(got["error"]["code"], "voice_service_node_name_taken");

    let id = node["id"].as_str().unwrap();
    for body in [
        json!({"url": "http://8.8.8.8/v1"}),
        json!({"url": "ws://10.0.0.5/v1"}),
        json!({"status": "paused"}),
        json!({"name": "env"}),
        json!({"name": "ok0"}),
    ] {
        let status = patch(&r, &a.admin, id, body.clone()).await;
        assert!(
            status == StatusCode::BAD_REQUEST || status == StatusCode::CONFLICT,
            "{body}: {status}"
        );
    }
}

#[sqlx::test]
async fn every_change_is_audited_without_the_url(pool: PgPool) {
    let r = rig(pool.clone(), test_config());
    let a = seed_actors(&r.app).await;
    let created = add(
        &r,
        &a.admin,
        "alpha",
        "tts",
        "http://secret-host.internal/v1",
    )
    .await;
    let id = created["id"].as_str().unwrap().to_string();
    assert_eq!(
        patch(&r, &a.admin, &id, json!({"status": "disabled"})).await,
        StatusCode::OK
    );
    let deleted = send(
        &r.app,
        json_req("DELETE", &format!("{NODES}/{id}"), Some(&a.admin), None),
    )
    .await;
    assert_eq!(deleted.status(), StatusCode::NO_CONTENT);

    let rows: Vec<(String, String)> = sqlx::query_as(
        "SELECT action, target_email FROM audit_logs WHERE action LIKE 'voice_service_node_%'",
    )
    .fetch_all(&pool)
    .await
    .unwrap();
    let mut actions: Vec<_> = rows.iter().map(|r| r.0.as_str()).collect();
    actions.sort_unstable();
    assert_eq!(
        actions,
        [
            "voice_service_node_create",
            "voice_service_node_delete",
            "voice_service_node_update"
        ]
    );
    for (_, target) in &rows {
        assert!(target.contains(&id) && target.contains("alpha"));
        assert!(!target.contains("secret-host"));
    }
}

// ---------- 假的 ASR／TTS／健康端點 ----------

struct Fake {
    url: String,
    hits: Arc<AtomicUsize>,
    status: Arc<AtomicU16>,
    gate: Arc<tokio::sync::Semaphore>,
}

#[derive(Clone)]
struct FakeState {
    hits: Arc<AtomicUsize>,
    status: Arc<AtomicU16>,
    gate: Arc<tokio::sync::Semaphore>,
}

async fn handle(
    State(s): State<FakeState>,
    uri: axum::http::Uri,
    _body: Bytes,
) -> (StatusCode, Vec<u8>) {
    let path = uri.path().to_string();
    let is_call = path.ends_with("/audio/speech") || path.ends_with("/audio/transcriptions");
    if is_call {
        s.hits.fetch_add(1, Ordering::SeqCst);
        // 閘門：預設放行；測試要讓請求停在「進行中」時先把 permit 全拿走
        let _permit = s.gate.acquire().await.unwrap();
    }
    let code = StatusCode::from_u16(s.status.load(Ordering::SeqCst)).unwrap();
    if !code.is_success() {
        return (code, Vec::new());
    }
    if path.ends_with("/audio/transcriptions") {
        return (code, br#"{"text":"hello"}"#.to_vec());
    }
    (code, vec![1, 2, 3, 4])
}

async fn fake() -> Fake {
    let state = FakeState {
        hits: Arc::default(),
        status: Arc::new(AtomicU16::new(200)),
        gate: Arc::new(tokio::sync::Semaphore::new(1_000)),
    };
    let router = Router::new()
        .fallback(any(handle))
        .with_state(state.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        let _ = axum::serve(listener, router).await;
    });
    Fake {
        url: format!("http://{addr}/v1"),
        hits: state.hits,
        status: state.status,
        gate: state.gate,
    }
}

impl Fake {
    fn hits(&self) -> usize {
        self.hits.load(Ordering::SeqCst)
    }
    fn set_status(&self, code: u16) {
        self.status.store(code, Ordering::SeqCst);
    }
}

async fn eventually(secs: u64, mut ok: impl FnMut() -> bool) -> bool {
    let end = Instant::now() + Duration::from_secs(secs);
    while Instant::now() < end {
        if ok() {
            return true;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    ok()
}

fn tts(r: &Rig) -> PooledTts {
    PooledTts::new(
        r.state.voice_service_nodes.clone(),
        r.state.pool.clone(),
        "m".into(),
        None,
    )
}

fn asr(r: &Rig) -> PooledAsr {
    PooledAsr::new(
        r.state.voice_service_nodes.clone(),
        r.state.pool.clone(),
        "m".into(),
    )
}

// ---------- 節點池 ----------

#[sqlx::test]
async fn requests_go_to_a_registered_node_and_env_wins_ties(pool: PgPool) {
    let env = fake().await;
    let extra = fake().await;
    let mut config = test_config();
    config.voice_direct.tts_url = Some(env.url.clone());
    let r = rig(pool, config);
    let a = seed_actors(&r.app).await;
    add(&r, &a.admin, "extra", "tts", &extra.url).await;

    assert_eq!(
        tts(&r).synthesize_pcm("hi", "en").await,
        Ok(vec![1, 2, 3, 4])
    );
    assert_eq!((env.hits(), extra.hits()), (1, 0), "env first on a tie");
}

#[sqlx::test]
async fn a_registered_node_alone_serves_without_any_env_url(pool: PgPool) {
    let node = fake().await;
    let r = rig(pool, test_config());
    let a = seed_actors(&r.app).await;
    assert!(!r.state.voice_service_nodes.available(&r.state.pool).await);
    add(&r, &a.admin, "asr1", "asr", &node.url).await;
    assert!(
        !r.state.voice_service_nodes.available(&r.state.pool).await,
        "needs both kinds"
    );
    add(&r, &a.admin, "tts1", "tts", &node.url).await;
    assert!(r.state.voice_service_nodes.available(&r.state.pool).await);

    assert_eq!(
        asr(&r).transcribe(vec![0; 4], "en").await,
        Ok("hello".into())
    );
    assert_eq!(
        tts(&r).synthesize_pcm("hi", "en").await,
        Ok(vec![1, 2, 3, 4])
    );
}

#[sqlx::test]
async fn a_busy_node_is_skipped_for_an_idle_one(pool: PgPool) {
    let (a_node, b_node) = (fake().await, fake().await);
    let r = rig(pool, test_config());
    let a = seed_actors(&r.app).await;
    let first = add(&r, &a.admin, "a", "tts", &a_node.url).await;
    add(&r, &a.admin, "b", "tts", &b_node.url).await;
    let first_key = (Kind::Tts, db_id(&first));

    a_node.gate.forget_permits(1_000);
    let client = Arc::new(tts(&r));
    let held = {
        let client = client.clone();
        tokio::spawn(async move { client.synthesize_pcm("one", "en").await })
    };
    let nodes = r.state.voice_service_nodes.clone();
    assert!(eventually(10, || nodes.in_flight(first_key) == 1).await);

    assert_eq!(
        client.synthesize_pcm("two", "en").await,
        Ok(vec![1, 2, 3, 4])
    );
    assert_eq!(b_node.hits(), 1, "the idle node took the second request");

    a_node.gate.add_permits(1_000);
    assert_eq!(held.await.unwrap(), Ok(vec![1, 2, 3, 4]));
    assert!(eventually(10, || nodes.in_flight(first_key) == 0).await);
}

/// 連不上的網址。socket 綁定但不 listen，持有到測試結束：連線一律被拒，平行的測試
/// 也拿不到這個埠。
struct DeadUrl {
    _reserved: tokio::net::TcpSocket,
    url: String,
}

fn dead_url() -> DeadUrl {
    let reserved = tokio::net::TcpSocket::new_v4().unwrap();
    reserved.bind("127.0.0.1:0".parse().unwrap()).unwrap();
    let url = format!("http://{}/v1", reserved.local_addr().unwrap());
    DeadUrl {
        _reserved: reserved,
        url,
    }
}

#[sqlx::test]
async fn a_server_error_is_retried_elsewhere_but_never_degrades_the_node(pool: PgPool) {
    let (bad, good) = (fake().await, fake().await);
    bad.set_status(500);
    let r = rig(pool, test_config());
    let a = seed_actors(&r.app).await;
    let first = add(&r, &a.admin, "a-bad", "tts", &bad.url).await;
    add(&r, &a.admin, "b-good", "tts", &good.url).await;
    let key = (Kind::Tts, db_id(&first));
    let client = tts(&r);

    // 5xx 可能是學生的輸入造成：每次都換節點重試成功，但不能把共用節點推到不健康
    for round in 1..=FAILURES_TO_DEGRADE * 2 {
        assert_eq!(
            client.synthesize_pcm("hi", "en").await,
            Ok(vec![1, 2, 3, 4]),
            "round {round}: the retry lands on the good node"
        );
    }
    assert_eq!(bad.hits(), (FAILURES_TO_DEGRADE * 2) as usize);
    assert!(r.state.voice_service_nodes.is_healthy(key));
}

#[sqlx::test]
async fn a_rejected_request_is_not_retried_and_does_not_hurt_the_node(pool: PgPool) {
    let (picky, other) = (fake().await, fake().await);
    picky.set_status(400);
    let r = rig(pool, test_config());
    let a = seed_actors(&r.app).await;
    let first = add(&r, &a.admin, "a-picky", "tts", &picky.url).await;
    add(&r, &a.admin, "b-other", "tts", &other.url).await;
    let key = (Kind::Tts, db_id(&first));
    let client = tts(&r);

    for _ in 0..FAILURES_TO_DEGRADE * 2 {
        assert!(client.synthesize_pcm("bad input", "en").await.is_err());
    }
    assert_eq!(
        other.hits(),
        0,
        "a rejected request is not retried elsewhere"
    );
    assert!(
        r.state.voice_service_nodes.is_healthy(key),
        "one student's bad requests cannot degrade a shared node"
    );
}

#[sqlx::test]
async fn an_unreachable_node_degrades_after_three_and_is_then_skipped(pool: PgPool) {
    let good = fake().await;
    let dead = dead_url();
    let r = rig(pool, test_config());
    let a = seed_actors(&r.app).await;
    let first = add(&r, &a.admin, "a-dead", "tts", &dead.url).await;
    add(&r, &a.admin, "b-good", "tts", &good.url).await;
    let key = (Kind::Tts, db_id(&first));
    let client = tts(&r);

    for round in 1..=FAILURES_TO_DEGRADE {
        assert_eq!(
            client.synthesize_pcm("hi", "en").await,
            Ok(vec![1, 2, 3, 4]),
            "round {round}: the retry lands on the good node"
        );
    }
    assert!(!r.state.voice_service_nodes.is_healthy(key));

    let before = good.hits();
    assert_eq!(
        client.synthesize_pcm("hi", "en").await,
        Ok(vec![1, 2, 3, 4])
    );
    assert_eq!(good.hits(), before + 1, "served by the good node alone");
}

#[sqlx::test]
async fn when_every_node_fails_the_request_fails_after_one_retry(pool: PgPool) {
    let (x, y, z) = (fake().await, fake().await, fake().await);
    for f in [&x, &y, &z] {
        f.set_status(503);
    }
    let r = rig(pool, test_config());
    let a = seed_actors(&r.app).await;
    for (name, f) in [("x", &x), ("y", &y), ("z", &z)] {
        add(&r, &a.admin, name, "asr", &f.url).await;
    }
    assert!(asr(&r).transcribe(vec![0; 4], "en").await.is_err());
    assert_eq!(x.hits() + y.hits() + z.hits(), 2, "one try plus one retry");
}

/// 上層（辨識重試）靠錯誤類別決定要不要再試：暫時性的（5xx、連不上、沒有節點）值得再試，
/// 請求本身被拒的再試也沒用。
#[sqlx::test]
async fn the_error_class_survives_so_callers_can_tell_transient_from_final(pool: PgPool) {
    use socrates_chat_backend::voice::orchestrator::VoiceBackendError;
    let (sick, picky) = (fake().await, fake().await);
    sick.set_status(503);
    picky.set_status(400);
    let r = rig(pool, test_config());
    let a = seed_actors(&r.app).await;
    let client = asr(&r);

    assert_eq!(
        client.transcribe(vec![0; 4], "en").await,
        Err(VoiceBackendError::Unreachable),
        "no node at all is worth retrying: a probe may bring one back"
    );

    let sick_node = add(&r, &a.admin, "sick", "asr", &sick.url).await;
    assert_eq!(
        client.transcribe(vec![0; 4], "en").await,
        Err(VoiceBackendError::ServerError)
    );
    assert_eq!(
        patch(
            &r,
            &a.admin,
            sick_node["id"].as_str().unwrap(),
            json!({"status": "disabled"})
        )
        .await,
        StatusCode::OK
    );

    add(&r, &a.admin, "picky", "asr", &picky.url).await;
    assert_eq!(
        client.transcribe(vec![0; 4], "en").await,
        Err(VoiceBackendError::Failed)
    );
}

#[sqlx::test]
async fn no_node_means_failure_without_any_request(pool: PgPool) {
    let r = rig(pool, test_config());
    assert!(tts(&r).synthesize_pcm("hi", "en").await.is_err());
    assert!(asr(&r).transcribe(vec![0; 4], "en").await.is_err());
}

#[sqlx::test]
async fn draining_and_disabled_nodes_take_no_new_requests(pool: PgPool) {
    let (drain, off, live) = (fake().await, fake().await, fake().await);
    let r = rig(pool, test_config());
    let a = seed_actors(&r.app).await;
    let d = add(&r, &a.admin, "a-drain", "tts", &drain.url).await;
    let o = add(&r, &a.admin, "b-off", "tts", &off.url).await;
    add(&r, &a.admin, "c-live", "tts", &live.url).await;
    for (node, status) in [(&d, "draining"), (&o, "disabled")] {
        assert_eq!(
            patch(
                &r,
                &a.admin,
                node["id"].as_str().unwrap(),
                json!({"status": status})
            )
            .await,
            StatusCode::OK
        );
    }
    let client = tts(&r);
    for _ in 0..3 {
        assert!(client.synthesize_pcm("hi", "en").await.is_ok());
    }
    assert_eq!((drain.hits(), off.hits(), live.hits()), (0, 0, 3));
}

#[sqlx::test]
async fn editing_and_deleting_take_effect_immediately(pool: PgPool) {
    let (old, new) = (fake().await, fake().await);
    let r = rig(pool, test_config());
    let a = seed_actors(&r.app).await;
    let node = add(&r, &a.admin, "n", "tts", &old.url).await;
    let id = node["id"].as_str().unwrap();
    let client = tts(&r);
    assert!(client.synthesize_pcm("hi", "en").await.is_ok());
    assert_eq!((old.hits(), new.hits()), (1, 0));

    assert_eq!(
        patch(&r, &a.admin, id, json!({"url": new.url})).await,
        StatusCode::OK
    );
    assert!(client.synthesize_pcm("hi", "en").await.is_ok());
    assert_eq!(
        (old.hits(), new.hits()),
        (1, 1),
        "the edited URL is used at once"
    );

    let removed = send(
        &r.app,
        json_req("DELETE", &format!("{NODES}/{id}"), Some(&a.admin), None),
    )
    .await;
    assert_eq!(removed.status(), StatusCode::NO_CONTENT);
    assert!(client.synthesize_pcm("hi", "en").await.is_err());
}

// ---------- 健康探測與服務清單 ----------

#[sqlx::test]
async fn three_failed_probes_degrade_a_node_and_one_success_restores_it(pool: PgPool) {
    let f = fake().await;
    let r = rig(pool, test_config());
    let a = seed_actors(&r.app).await;
    let created = add(&r, &a.admin, "n", "tts", &f.url).await;
    let key = (Kind::Tts, db_id(&created));
    let nodes = r.state.voice_service_nodes.clone();

    nodes.probe_all(&r.state).await;
    assert!(nodes.is_healthy(key));

    f.set_status(500);
    for _ in 0..FAILURES_TO_DEGRADE - 1 {
        nodes.probe_all(&r.state).await;
        assert!(nodes.is_healthy(key), "not yet degraded");
    }
    nodes.probe_all(&r.state).await;
    assert!(!nodes.is_healthy(key));
    assert!(
        nodes
            .candidates(&r.state.pool, Kind::Tts, &[])
            .await
            .is_empty()
    );

    f.set_status(204);
    nodes.probe_all(&r.state).await;
    assert!(nodes.is_healthy(key));
}

#[sqlx::test]
async fn the_services_page_lists_service_nodes_and_dedupes_monitored_urls(pool: PgPool) {
    let f = fake().await;
    let mut config = test_config();
    config.voice_direct.tts_url = Some("http://127.0.0.1:2/v1".into());
    config.monitored_services = socrates_chat_backend::observability::service_monitor::MonitoredService::parse(
        &json!([
            {"name": "tts", "label": "TTS", "impact": "Voice", "url": "http://127.0.0.1:2/health"},
            {"name": "other", "label": "Other", "impact": "Misc", "url": "http://127.0.0.1:3/health"}
        ])
        .to_string(),
    )
    .unwrap();
    let r = rig(pool, config);
    let a = seed_actors(&r.app).await;
    let created = add(&r, &a.admin, "gpu", "asr", &f.url).await;
    let key = (Kind::Asr, db_id(&created));
    for _ in 0..FAILURES_TO_DEGRADE {
        r.state.voice_service_nodes.record_probe(key, false);
    }

    let res = send(&r.app, get("/api/admin/services", Some(&a.admin))).await;
    assert_eq!(res.status(), StatusCode::OK);
    let body = json_body(res).await;
    let names: Vec<_> = body["services"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| s["name"].as_str().unwrap())
        .collect();
    assert!(!names.contains(&"tts"), "same URL as env-tts: {names:?}");
    assert!(names.contains(&"other"), "{names:?}");

    let nodes = body["voice_service_nodes"].as_array().unwrap();
    assert_eq!(nodes.len(), 2);
    let by = |label: &str| nodes.iter().find(|n| n["label"] == label).unwrap().clone();
    let env = by(ENV_TTS);
    assert_eq!(env["read_only"], true);
    assert_eq!(env["kind"], "tts");
    let gpu = by("gpu");
    assert_eq!(gpu["read_only"], false);
    assert_eq!(gpu["kind"], "asr");
    assert_eq!(gpu["id"], created["id"]);
    assert_eq!(gpu["url"], f.url);
    assert_eq!(gpu["node_status"], "active");
    assert_eq!(gpu["healthy"], false);
    assert_eq!(gpu["in_flight"], 0);
    for field in [
        "impact",
        "target",
        "status",
        "availability",
        "recent_events",
    ] {
        assert!(gpu.get(field).is_some(), "missing {field}");
    }

    let res = send(&r.app, get("/api/admin/services", Some(&a.student))).await;
    assert_eq!(res.status(), StatusCode::FORBIDDEN);
}

#[sqlx::test]
async fn the_services_page_has_no_service_nodes_when_none_exist(pool: PgPool) {
    let r = rig(pool, test_config());
    let a = seed_actors(&r.app).await;
    let res = send(&r.app, get("/api/admin/services", Some(&a.admin))).await;
    assert_eq!(json_body(res).await["voice_service_nodes"], json!([]));
}

#[sqlx::test]
async fn check_now_probes_a_service_node(pool: PgPool) {
    let f = fake().await;
    let r = rig(pool, test_config());
    let a = seed_actors(&r.app).await;
    add(&r, &a.admin, "n", "tts", &f.url).await;
    let listed = json_body(send(&r.app, get("/api/admin/services", Some(&a.admin))).await).await;
    let name = listed["voice_service_nodes"][0]["name"].as_str().unwrap();
    let res = send(
        &r.app,
        json_req(
            "POST",
            "/api/admin/services/check",
            Some(&a.admin),
            Some(json!({"name": name})),
        ),
    )
    .await;
    assert_eq!(res.status(), StatusCode::OK);
    assert_eq!(json_body(res).await["status"], "healthy");
}

// ---------- 節點請求計數（後台可觀測） ----------

/// `socrates_voice_service_requests_total{kind="…",outcome="…"}` 的值；沒出現就是 0。
async fn request_count(r: &Rig, admin: &str, kind: &str, outcome: &str) -> u64 {
    let res = send(&r.app, get("/api/admin/metrics", Some(admin))).await;
    assert_eq!(res.status(), StatusCode::OK);
    let needle =
        format!("socrates_voice_service_requests_total{{kind=\"{kind}\",outcome=\"{outcome}\"}} ");
    text_body(res)
        .await
        .lines()
        .find_map(|l| l.strip_prefix(&needle).map(|v| v.trim().parse().unwrap()))
        .unwrap_or(0)
}

#[sqlx::test]
async fn every_node_attempt_is_counted_by_kind_and_outcome(pool: PgPool) {
    let node = fake().await;
    let r = rig(pool, test_config());
    let a = seed_actors(&r.app).await;
    add(&r, &a.admin, "only", "tts", &node.url).await;
    let client = tts(&r);

    assert!(client.synthesize_pcm("hi", "en").await.is_ok());
    assert_eq!(request_count(&r, &a.admin, "tts", "ok").await, 1);

    // 只有一個節點：5xx 之後沒有別的節點可換，不算 no_node
    node.set_status(500);
    assert!(client.synthesize_pcm("hi", "en").await.is_err());
    assert_eq!(request_count(&r, &a.admin, "tts", "server_error").await, 1);

    node.set_status(400);
    assert!(client.synthesize_pcm("hi", "en").await.is_err());
    assert_eq!(request_count(&r, &a.admin, "tts", "client_error").await, 1);

    assert_eq!(request_count(&r, &a.admin, "tts", "ok").await, 1);
    assert_eq!(request_count(&r, &a.admin, "tts", "no_node").await, 0);
    assert_eq!(
        request_count(&r, &a.admin, "asr", "ok").await,
        0,
        "asr and tts are counted apart"
    );
}

#[sqlx::test]
async fn unreachable_and_missing_nodes_are_counted_per_kind(pool: PgPool) {
    let r = rig(pool, test_config());
    let a = seed_actors(&r.app).await;

    // 沒有任何辨識節點
    assert!(asr(&r).transcribe(vec![0; 4], "en").await.is_err());
    assert_eq!(request_count(&r, &a.admin, "asr", "no_node").await, 1);

    // 登錄的合成節點連不上
    let dead = dead_url();
    add(&r, &a.admin, "dead", "tts", &dead.url).await;
    assert!(tts(&r).synthesize_pcm("hi", "en").await.is_err());
    assert_eq!(request_count(&r, &a.admin, "tts", "unreachable").await, 1);
    assert_eq!(request_count(&r, &a.admin, "tts", "no_node").await, 0);
}

/// 節點密鑰加密用的測試金鑰（與教師 key 相同做法，`TEACHER_KEY_ENCRYPTION_KEYS`）。
const TOKEN_KEY: &str = "k1:MDEyMzQ1Njc4OWFiY2RlZjAxMjM0NTY3ODlhYmNkZWY=";

fn with_token_key(mut config: Config) -> Config {
    config.teacher_key_cipher = Some(Arc::new(
        socrates_chat_backend::teacher_keys::crypto::KeyCipher::parse(TOKEN_KEY).unwrap(),
    ));
    config
}

/// 資料庫裡節點密鑰的密文與金鑰編號（沒有密鑰時兩者都是 `None`）。
async fn stored_token(pool: &PgPool, id: &str) -> (Option<Vec<u8>>, Option<String>) {
    sqlx::query_as("SELECT token_ciphertext, token_key_id FROM voice_service_nodes WHERE id = $1")
        .bind(Uuid::parse_str(id).unwrap())
        .fetch_one(pool)
        .await
        .unwrap()
}

#[sqlx::test]
async fn a_session_node_keeps_its_own_token_encrypted_and_never_shows_it(pool: PgPool) {
    let r = rig(pool.clone(), with_token_key(test_config()));
    let a = seed_actors(&r.app).await;
    let (status, created) = create_status(
        &r,
        &a.admin,
        json!({"name": "laptop", "kind": "session", "url": "http://100.64.0.5:8300", "token": "s3cret-token"}),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{created}");
    assert_eq!(created["token_set"], true);
    assert!(!created.to_string().contains("s3cret-token"), "{created}");
    let id = created["id"].as_str().unwrap();

    let (ciphertext, key_id) = stored_token(&pool, id).await;
    let ciphertext = ciphertext.expect("the token is stored");
    assert_eq!(key_id.as_deref(), Some("k1"));
    assert!(
        !ciphertext.windows(10).any(|w| w == b"s3cret-tok"),
        "the stored bytes are not the plaintext"
    );

    let res = send(&r.app, json_req("GET", NODES, Some(a.admin.as_str()), None)).await;
    let listed = json_body(res).await;
    let row = listed
        .as_array()
        .unwrap()
        .iter()
        .find(|n| n["name"] == "laptop")
        .unwrap();
    assert_eq!(row["token_set"], true);
    assert!(!listed.to_string().contains("s3cret-token"));

    // 改成新的密鑰；空字串清除；不傳 token 的修改不動密鑰
    assert_eq!(
        patch(&r, &a.admin, id, json!({"token": "rotated-token"})).await,
        StatusCode::OK
    );
    let (rotated, _) = stored_token(&pool, id).await;
    assert_ne!(rotated.as_deref(), Some(ciphertext.as_slice()));
    // 同一個主機與埠（只差結尾斜線）不算換位址
    assert_eq!(
        patch(&r, &a.admin, id, json!({"url": "http://100.64.0.5:8300/"})).await,
        StatusCode::OK
    );
    assert!(stored_token(&pool, id).await.0.is_some());
    assert_eq!(
        patch(&r, &a.admin, id, json!({"token": ""})).await,
        StatusCode::OK
    );
    assert_eq!(stored_token(&pool, id).await, (None, None));
}

#[sqlx::test]
async fn a_token_belongs_only_to_a_session_node(pool: PgPool) {
    let r = rig(pool, with_token_key(test_config()));
    let a = seed_actors(&r.app).await;
    let (status, got) = create_status(
        &r,
        &a.admin,
        json!({"name": "asr1", "kind": "asr", "url": "http://10.0.0.5/v1", "token": "x"}),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(got["error"]["code"], "token_not_for_kind");

    let node = add(&r, &a.admin, "tts1", "tts", "http://10.0.0.5:8100/v1").await;
    let id = node["id"].as_str().unwrap();
    assert_eq!(
        patch(&r, &a.admin, id, json!({"token": "x"})).await,
        StatusCode::BAD_REQUEST
    );
}

#[sqlx::test]
async fn saving_a_token_needs_the_encryption_key(pool: PgPool) {
    let r = rig(pool.clone(), test_config());
    let a = seed_actors(&r.app).await;
    let (status, got) = create_status(
        &r,
        &a.admin,
        json!({"name": "laptop", "kind": "session", "url": "http://100.64.0.5:8300", "token": "s3cret-token"}),
    )
    .await;
    // 不退回明文保存，也不建立節點
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(got["error"]["code"], "token_encryption_unavailable");
    let count: (i64,) =
        sqlx::query_as("SELECT count(*) FROM voice_service_nodes WHERE name = 'laptop'")
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(count.0, 0);
}

#[sqlx::test]
async fn moving_a_session_node_drops_the_token_unless_a_new_one_is_given(pool: PgPool) {
    let r = rig(pool.clone(), with_token_key(test_config()));
    let a = seed_actors(&r.app).await;
    let (status, created) = create_status(
        &r,
        &a.admin,
        json!({"name": "laptop", "kind": "session", "url": "http://100.64.0.5:8300", "token": "s3cret-token"}),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{created}");
    let id = created["id"].as_str().unwrap();

    // 管理頁每次都送出網址：沒換位址就保留密鑰
    assert_eq!(
        patch(
            &r,
            &a.admin,
            id,
            json!({"name": "laptop2", "url": "http://100.64.0.5:8300"})
        )
        .await,
        StatusCode::OK
    );
    assert!(stored_token(&pool, id).await.0.is_some());

    // 換主機、換埠都不能把舊密鑰帶到新位址
    for url in ["http://100.64.0.6:8300", "http://100.64.0.6:9300"] {
        assert_eq!(
            patch(&r, &a.admin, id, json!({"token": "s3cret-token"})).await,
            StatusCode::OK
        );
        let res = send(
            &r.app,
            json_req(
                "PATCH",
                &format!("{NODES}/{id}"),
                Some(a.admin.as_str()),
                Some(json!({"url": url})),
            ),
        )
        .await;
        assert_eq!(res.status(), StatusCode::OK);
        assert_eq!(json_body(res).await["token_set"], false, "{url}");
        assert_eq!(stored_token(&pool, id).await, (None, None), "{url}");
    }

    // 換位址時一起給新密鑰：保存新的
    assert_eq!(
        patch(
            &r,
            &a.admin,
            id,
            json!({"url": "http://100.64.0.7:8300", "token": "next-token"})
        )
        .await,
        StatusCode::OK
    );
    assert!(stored_token(&pool, id).await.0.is_some());
}

#[sqlx::test]
async fn a_session_node_needs_https_outside_loopback_and_the_tailnet(pool: PgPool) {
    let r = rig(pool.clone(), test_config());
    let a = seed_actors(&r.app).await;
    let _ = add(
        &r,
        &a.admin,
        "tls",
        "session",
        "https://voice.internal:8300",
    )
    .await;

    // 內網位址但不是本機或 tailnet：明文不收
    let (status, got) = create_status(
        &r,
        &a.admin,
        json!({"name": "lan", "kind": "session", "url": "http://192.168.1.5:8300"}),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{got}");
    assert_eq!(got["error"]["code"], "session_url_requires_https");

    let node = add(&r, &a.admin, "laptop", "session", "http://100.64.0.5:8300").await;
    let id = node["id"].as_str().unwrap();
    assert_eq!(
        patch(&r, &a.admin, id, json!({"url": "http://10.0.0.5:8300"})).await,
        StatusCode::BAD_REQUEST
    );
    let url: (String,) = sqlx::query_as("SELECT url FROM voice_service_nodes WHERE id = $1")
        .bind(Uuid::parse_str(id).unwrap())
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(url.0, node["url"]);
}

#[sqlx::test]
async fn the_deployer_can_allow_plain_http_to_other_hosts(pool: PgPool) {
    let mut config = test_config();
    config.voice_direct.allow_insecure_node_http = true;
    let r = rig(pool, config);
    let a = seed_actors(&r.app).await;
    // 同一份 compose 的服務名稱
    let node = add(&r, &a.admin, "compose", "session", "http://voice-node:8300").await;
    let id = node["id"].as_str().unwrap();
    assert_eq!(
        patch(&r, &a.admin, id, json!({"url": "http://192.168.1.5:8300"})).await,
        StatusCode::OK
    );
    // 開關只放寬明文 http，不放寬「節點必須是內網」
    let (status, got) = create_status(
        &r,
        &a.admin,
        json!({"name": "public", "kind": "session", "url": "http://example.com:8300"}),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{got}");
    assert_eq!(got["error"]["code"], "service_url_not_internal");
}

#[test]
fn the_session_socket_drops_credentials() {
    use socrates_chat_backend::voice::{nodes::NodeStatus, service_nodes::ServiceNode};

    let node = ServiceNode {
        id: NodeId::Db(Uuid::new_v4()),
        kind: Kind::Session,
        name: "laptop".into(),
        url: "http://user:pw@100.64.0.5:8300/v1".into(),
        status: NodeStatus::Active,
        token: None,
    };
    let url = node.session_ws_url(false).unwrap();
    assert_eq!(url.username(), "");
    assert_eq!(url.password(), None);
}

#[test]
fn a_node_is_healthy_only_when_ready_and_speaking_our_protocol() {
    use socrates_chat_backend::voice::service_nodes::node_health_ok;

    let body = |ready: bool, protocol: &str| {
        serde_json::from_str::<Value>(&format!(r#"{{"ready":{ready},"protocol":{protocol}}}"#))
            .unwrap()
    };
    assert!(node_health_ok(&body(true, "[1]")));
    assert!(node_health_ok(&body(true, "[2, 1]")));
    assert!(!node_health_ok(&body(true, "[2]")));
    assert!(!node_health_ok(&body(false, "[1]")));
    assert!(!node_health_ok(&json!({"ready": true})));
}
