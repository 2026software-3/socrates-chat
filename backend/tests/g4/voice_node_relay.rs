//! 獨立語音節點（S-21）的轉接端到端測試。
//!
//! 瀏覽器只看到既有的語音事件；本體把它們翻成節點協定送給一個假節點（真的 WebSocket 伺服器），
//! 假節點的回應再翻回瀏覽器事件。這裡驗證整條路徑：瀏覽器音訊 → 節點辨識與輪次 → 本體送出訊息
//! 與 AI 串流 → 節點合成 → 瀏覽器收到文字與音訊、回覆結束。

use socrates_chat_backend::voice::service_nodes::NodeToken;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use crate::common::Script::*;
use crate::common::*;
use axum::{
    Router,
    extract::{
        State, WebSocketUpgrade,
        ws::{Message as NodeMsg, WebSocket},
    },
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Response},
};
use base64::{Engine, engine::general_purpose::STANDARD};
use futures_util::{SinkExt, StreamExt};
use serde_json::{Value, json};
use sqlx::PgPool;
use tokio::{net::TcpListener, time::timeout};
use tokio_tungstenite::tungstenite::{Message as WsMsg, client::IntoClientRequest, http::header};

const SPOKEN: &str = "我覺得知識來自經驗";
/// 節點合成的假音訊長度（24 kHz、16-bit、單聲道，20 ms）。
const FAKE_PCM_BYTES: usize = 960;

/// 假節點收到的所有事件（文字事件原樣；二進位訊框只記長度）。
type NodeLog = Arc<Mutex<Vec<Value>>>;

/// 假節點的狀態：事件紀錄，與（若設定）它要求的 bearer 密鑰。
#[derive(Clone)]
struct FakeNode {
    log: NodeLog,
    token: Option<&'static str>,
}

async fn node_session(
    ws: WebSocketUpgrade,
    headers: HeaderMap,
    State(node): State<FakeNode>,
) -> Response {
    // 與真的節點相同：密鑰不符在升級連線之前回 401
    if let Some(token) = node.token {
        let expected = format!("Bearer {token}");
        let given = headers
            .get(header::AUTHORIZATION)
            .and_then(|value| value.to_str().ok());
        if given != Some(expected.as_str()) {
            return StatusCode::UNAUTHORIZED.into_response();
        }
    }
    ws.on_upgrade(move |socket| node_side(socket, node.log))
}

/// 假節點的行為：`session.start` 後回 `session.ready`；收到第一段音訊就「聽到」`SPOKEN` 並宣告一輪結束；
/// 收到回覆的 `reply.end` 後合成一段音訊（前 4 位元組是大端 reply_id）並回 `reply.done`。
async fn node_side(socket: WebSocket, log: NodeLog) {
    let (mut tx, mut rx) = socket.split();
    let mut heard = false;
    while let Some(Ok(message)) = rx.next().await {
        match message {
            NodeMsg::Text(raw) => {
                let event: Value = serde_json::from_str(raw.as_str()).unwrap();
                log.lock().unwrap().push(event.clone());
                match event["type"].as_str() {
                    Some("session.start") => {
                        let ready = json!({"type": "session.ready"}).to_string();
                        if tx.send(NodeMsg::Text(ready.into())).await.is_err() {
                            return;
                        }
                    }
                    Some("reply.end") => {
                        let reply = event["reply_id"].as_u64().unwrap() as u32;
                        let mut frame = reply.to_be_bytes().to_vec();
                        frame.extend(vec![0u8; FAKE_PCM_BYTES]);
                        let done = json!({"type": "reply.done", "reply_id": reply}).to_string();
                        if tx.send(NodeMsg::Binary(frame.into())).await.is_err()
                            || tx.send(NodeMsg::Text(done.into())).await.is_err()
                        {
                            return;
                        }
                    }
                    _ => {}
                }
            }
            NodeMsg::Binary(bytes) => {
                log.lock()
                    .unwrap()
                    .push(json!({"type": "binary", "len": bytes.len()}));
                if !heard {
                    heard = true;
                    for event in [
                        json!({"type": "speech.started"}),
                        json!({"type": "speech.stopped"}),
                        json!({"type": "utterance.transcribed", "text": SPOKEN}),
                        json!({"type": "turn.ready", "text": SPOKEN}),
                    ] {
                        if tx
                            .send(NodeMsg::Text(event.to_string().into()))
                            .await
                            .is_err()
                        {
                            return;
                        }
                    }
                }
            }
            NodeMsg::Close(_) => return,
            _ => {}
        }
    }
}

async fn spawn_node(log: NodeLog, token: Option<&'static str>) -> u16 {
    let app = Router::new()
        .route("/v1/session", axum::routing::get(node_session))
        .with_state(FakeNode { log, token });
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    port
}

async fn spawn_app(router: Router) -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    tokio::spawn(async move {
        axum::serve(
            listener,
            router.into_make_service_with_connect_info::<std::net::SocketAddr>(),
        )
        .await
        .unwrap();
    });
    port
}

type BrowserTx = futures_util::stream::SplitSink<
    tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>,
    WsMsg,
>;
type BrowserRx = futures_util::stream::SplitStream<
    tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>,
>;

async fn connect_browser(port: u16, conv: &str, cookie: &str) -> (BrowserTx, BrowserRx) {
    let mut req = format!("ws://127.0.0.1:{port}/api/conversations/{conv}/voice")
        .into_client_request()
        .unwrap();
    req.headers_mut()
        .insert(header::COOKIE, cookie.parse().unwrap());
    req.headers_mut()
        .insert(header::ORIGIN, APP_URL.parse().unwrap());
    let (ws, _) = tokio_tungstenite::connect_async(req).await.unwrap();
    ws.split()
}

async fn next_browser_event(rx: &mut BrowserRx) -> Value {
    loop {
        let frame = timeout(Duration::from_secs(5), rx.next())
            .await
            .expect("timed out waiting for a browser event")
            .expect("browser socket ended")
            .expect("browser socket error");
        if let WsMsg::Text(raw) = frame {
            return serde_json::from_str(raw.as_str()).unwrap();
        }
    }
}

/// 所有事件型別直到 `response.done` 為止（含它）。
async fn events_until_response_done(rx: &mut BrowserRx) -> Vec<Value> {
    let mut events = Vec::new();
    loop {
        let event = next_browser_event(rx).await;
        let done = event["type"] == "response.done";
        events.push(event);
        if done {
            return events;
        }
    }
}

#[sqlx::test]
async fn a_turn_runs_through_the_separate_voice_node(pool: PgPool) {
    spoken_turn_through_the_node(pool, None, None).await;
}

/// 節點要求密鑰、本體設定了同一組值：轉接要以 bearer 連上，一輪照常完成。
#[sqlx::test]
async fn a_turn_sends_the_node_token_as_a_bearer(pool: PgPool) {
    spoken_turn_through_the_node(pool, Some("s3cret"), Some("s3cret")).await;
}

/// 節點要求密鑰、本體沒有設定：節點回 401，這一輪不會經過節點，也不會有任何節點事件。
#[sqlx::test]
async fn a_node_that_wants_a_token_refuses_a_backend_without_one(pool: PgPool) {
    register_fixture_pool(&pool);
    let log: NodeLog = Arc::default();
    let node_port = spawn_node(log.clone(), Some("s3cret")).await;
    let mut config = test_config();
    config.voice_direct.node_url = Some(format!("http://127.0.0.1:{node_port}"));
    let app = test_app_with_config(pool.clone(), FakeAi::with(vec![]), config);
    let a = seed_actors(&app).await;
    let conv = start_conversation(&app, &a).await;
    let port = spawn_app(app.clone()).await;
    let (_tx, mut rx) = connect_browser(port, &conv, &a.student).await;
    // 節點拒絕密鑰時，本體連不上任何節點，這條語音連線結束；過程中瀏覽器不會收到語音事件
    let mut kinds: Vec<String> = Vec::new();
    let ended = timeout(Duration::from_secs(5), async {
        while let Some(Ok(frame)) = rx.next().await {
            if let WsMsg::Text(raw) = frame {
                let event: Value = serde_json::from_str(raw.as_str()).unwrap();
                kinds.push(event["type"].as_str().unwrap_or_default().to_string());
            }
        }
    })
    .await;
    assert!(ended.is_ok(), "the browser socket should end: {kinds:?}");
    assert!(
        !kinds
            .iter()
            .any(|kind| kind == "conversation.item.input_audio_transcription.completed"),
        "{kinds:?}"
    );
    assert!(
        log.lock().unwrap().is_empty(),
        "a refused node sees no session events"
    );
}

async fn spoken_turn_through_the_node(
    pool: PgPool,
    node_token: Option<&'static str>,
    backend_token: Option<&str>,
) {
    register_fixture_pool(&pool);
    let log: NodeLog = Arc::default();
    let node_port = spawn_node(log.clone(), node_token).await;

    // 只設定節點，不設定內建 ASR／TTS：語音只能經節點進行
    let mut config = test_config();
    config.voice_direct.node_url = Some(format!("http://127.0.0.1:{node_port}"));
    config.voice_direct.node_token = backend_token.map(|t| NodeToken::new(t.to_string()));
    let ai = FakeAi::with(vec![Reply(vec![
        "你為什麼這樣認為？&#1",
        "0;請舉一個例子。<<<META>>>{\"question_type\":\"clarify\"}",
    ])]);
    let app = test_app_with_config(pool.clone(), ai, config);

    let a = seed_actors(&app).await;
    let conv = start_conversation(&app, &a).await;
    let detail = json_body(
        send(
            &app,
            get(&format!("/api/conversations/{conv}"), Some(&a.student)),
        )
        .await,
    )
    .await;
    assert_eq!(
        detail["voice_realtime"], true,
        "a healthy node enables voice"
    );

    let port = spawn_app(app.clone()).await;
    let (mut tx, mut rx) = connect_browser(port, &conv, &a.student).await;
    assert_eq!(
        next_browser_event(&mut rx).await["type"],
        "sglang.input_audio.accepted"
    );

    // 瀏覽器送一段音訊（靜音即可；辨識與輪次由假節點決定）
    let pcm = STANDARD.encode(vec![0u8; 1024]);
    tx.send(WsMsg::Text(
        json!({"type": "input_audio_buffer.append", "event_id": "ev", "audio": pcm})
            .to_string()
            .into(),
    ))
    .await
    .unwrap();

    let events = events_until_response_done(&mut rx).await;
    let kinds: Vec<&str> = events.iter().filter_map(|e| e["type"].as_str()).collect();
    for expected in [
        "input_audio_buffer.speech_started",
        "input_audio_buffer.speech_stopped",
        "conversation.item.input_audio_transcription.completed",
        "response.created",
        "response.output_audio.delta",
    ] {
        assert!(kinds.contains(&expected), "missing {expected} in {kinds:?}");
    }
    let transcript = events
        .iter()
        .find(|e| e["type"] == "conversation.item.input_audio_transcription.completed")
        .unwrap();
    assert_eq!(transcript["transcript"], SPOKEN);

    let streamed: String = events
        .iter()
        .filter(|e| e["type"] == "response.output_text.delta")
        .filter_map(|e| e["delta"].as_str())
        .collect();
    assert!(
        streamed.contains("你為什麼這樣認為？\n請舉一個例子。"),
        "the AI text reaches the browser: {streamed}"
    );
    let done = events.last().unwrap();
    assert_eq!(done["response"]["status"], "completed");

    // 節點端：收到協定 v1 的開始、音訊、回覆與結束事件
    let node_events = log.lock().unwrap().clone();
    let kinds: Vec<&str> = node_events
        .iter()
        .filter_map(|e| e["type"].as_str())
        .collect();
    assert_eq!(node_events[0]["type"], "session.start");
    assert_eq!(node_events[0]["v"], 1);
    for expected in ["binary", "reply.start", "reply.text", "reply.end"] {
        assert!(
            kinds.contains(&expected),
            "node missing {expected}: {kinds:?}"
        );
    }
    let node_text: String = node_events
        .iter()
        .filter(|e| e["type"] == "reply.text")
        .filter_map(|e| e["delta"].as_str())
        .collect();
    assert!(
        node_text.contains("你為什麼這樣認為？\n請舉一個例子。"),
        "the node gets the reply text the AI produced: {node_text}"
    );
}

#[tokio::test]
async fn an_https_node_is_dialled_with_tls() {
    use socrates_chat_backend::voice::{
        node_relay::connect,
        nodes::{NodeId, NodeStatus},
        service_nodes::{Kind, ServiceNode},
    };
    use tokio::io::AsyncReadExt;

    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("https://{}", listener.local_addr().unwrap());
    let node = ServiceNode {
        id: NodeId::Env,
        kind: Kind::Session,
        name: "tls".into(),
        url,
        status: NodeStatus::Active,
        token: None,
    };
    let dial = connect(&node, "zh", None, false);
    tokio::pin!(dial);
    let (mut socket, _) = tokio::select! {
        biased;
        accepted = listener.accept() => accepted.unwrap(),
        _ = &mut dial => panic!("gave up without dialling the node"),
    };
    let first_byte = async move {
        let mut first = [0_u8; 1];
        let read = socket.read(&mut first).await.unwrap();
        (read == 1).then_some(first[0])
    };
    let (first, connected) = tokio::join!(first_byte, &mut dial);
    // 0x16 是 TLS handshake record：密鑰與語音不會以明文送出
    assert_eq!(first, Some(0x16));
    assert!(connected.is_err(), "the listener does not speak TLS");
}
