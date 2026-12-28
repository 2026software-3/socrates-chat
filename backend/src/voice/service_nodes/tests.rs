use uuid::Uuid;

use crate::voice::nodes::{NodeId, NodeStatus};

use super::*;

#[test]
fn the_health_url_depends_on_the_kind() {
    let url = |kind, base| health_url(kind, base, false).map(|u| u.to_string());
    assert_eq!(
        url(Kind::Tts, "http://10.0.0.5:8100/v1"),
        Some("http://10.0.0.5:8100/health".into())
    );
    assert_eq!(
        url(Kind::Asr, "https://asr.internal/v1?x=1#f"),
        Some("https://asr.internal/openapi.json".into())
    );
    assert_eq!(url(Kind::Tts, "ws://10.0.0.5/v1"), None);
    assert_eq!(url(Kind::Tts, "not a url"), None);
    let with_login = health_url(Kind::Tts, "http://user:pw@10.0.0.5:8100/v1", false).unwrap();
    assert_eq!(with_login.username(), "");
    assert_eq!(with_login.password(), None);
}

#[test]
fn kinds_round_trip() {
    for kind in [Kind::Asr, Kind::Tts, Kind::Session] {
        assert_eq!(Kind::parse(kind.as_str()), Some(kind));
    }
    assert_eq!(Kind::parse("llm"), None);
}

#[test]
fn the_env_session_node_carries_its_token_and_others_do_not() {
    let nodes = VoiceServiceNodes::new(None, None).with_env_session(
        Some("http://127.0.0.1:8300"),
        Some(NodeToken::new("s3cret".into())),
    );
    let env = nodes
        .env
        .iter()
        .find(|node| node.kind == Kind::Session)
        .unwrap();
    let token = env
        .token
        .as_ref()
        .expect("the env session node carries the token");
    assert_eq!(token.authorization(), "Bearer s3cret");
    // Debug 不顯示密鑰內容（節點本身的 Debug 也不會洩漏）
    assert!(!format!("{token:?}").contains("s3cret"));
    assert!(!format!("{env:?}").contains("s3cret"));
    // 管理頁登錄的節點沒有環境的密鑰
    assert!(node_at("http://10.0.0.5:8300").token.is_none());
}

fn node_at(url: &str) -> ServiceNode {
    ServiceNode {
        id: NodeId::Db(Uuid::new_v4()),
        kind: Kind::Session,
        name: "laptop".into(),
        url: url.into(),
        status: NodeStatus::Active,
        token: None,
    }
}

#[test]
fn the_session_socket_follows_the_base_url_scheme() {
    let ws = |url| node_at(url).session_ws_url(false).map(|u| u.to_string());
    assert_eq!(
        ws("http://100.64.0.5:8300"),
        Some("ws://100.64.0.5:8300/v1/session".into())
    );
    assert_eq!(
        ws("https://voice.internal/base/?x=1#f"),
        Some("wss://voice.internal/v1/session".into())
    );
    assert_eq!(ws("ws://100.64.0.5:8300"), None);
    assert_eq!(ws("not a url"), None);
}

#[test]
fn plain_http_is_only_for_loopback_and_the_tailnet() {
    let usable = |url: &str| {
        let socket = node_at(url).session_ws_url(false).is_some();
        // 健康探測與連線用同一條規則
        assert_eq!(
            socket,
            health_url(Kind::Session, url, false).is_some(),
            "{url}"
        );
        socket
    };
    for url in [
        "http://127.0.0.1:8300",
        "http://[::1]:8300",
        "http://localhost:8300",
        "http://100.64.0.1:8300",
        "http://100.127.255.254:8300",
        "http://[fd7a:115c:a1e0::1]:8300",
        "http://laptop.tail1234.ts.net:8300",
        "https://10.0.0.5:8300",
        "https://voice.internal",
    ] {
        assert!(usable(url), "{url}");
    }
    for url in [
        "http://10.0.0.5:8300",
        "http://192.168.1.5:8300",
        "http://172.17.0.1:8300",
        "http://100.63.255.255:8300",
        "http://100.128.0.1:8300",
        "http://[fd00::1]:8300",
        "http://voice-node:8300",
        "http://voice.internal:8300",
        "http://host.docker.internal:8300",
    ] {
        assert!(!usable(url), "{url}");
    }
}

#[test]
fn the_insecure_http_switch_opens_other_hosts_but_nothing_else() {
    let url = "http://voice-node:8300";
    assert_eq!(node_at(url).session_ws_url(false), None);
    assert_eq!(
        node_at(url).session_ws_url(true).map(|u| u.to_string()),
        Some("ws://voice-node:8300/v1/session".into())
    );
    assert!(health_url(Kind::Session, url, true).is_some());
    assert_eq!(node_at("ws://voice-node:8300").session_ws_url(true), None);
}

#[test]
fn the_session_socket_drops_credentials() {
    let url = node_at("http://user:pw@100.64.0.5:8300/v1")
        .session_ws_url(false)
        .unwrap();
    assert_eq!(url.username(), "");
    assert_eq!(url.password(), None);
}

#[test]
fn a_node_is_healthy_only_when_ready_and_speaking_our_protocol() {
    let body = |ready: bool, protocol: &str| {
        serde_json::from_str::<serde_json::Value>(&format!(
            r#"{{"ready":{ready},"protocol":{protocol}}}"#
        ))
        .unwrap()
    };
    assert!(node_health_ok(&body(true, "[1]")));
    assert!(node_health_ok(&body(true, "[2, 1]")));
    assert!(!node_health_ok(&body(true, "[2]")));
    assert!(!node_health_ok(&body(false, "[1]")));
    assert!(!node_health_ok(&serde_json::json!({"ready": true})));
}

#[test]
fn env_nodes_exist_only_for_the_urls_that_are_set() {
    let none = VoiceServiceNodes::new(None, None);
    assert!(none.env.is_empty());
    let both = VoiceServiceNodes::new(Some("http://a/v1"), Some("http://b/v1"));
    let names: Vec<_> = both.env.iter().map(|n| n.name.as_str()).collect();
    assert_eq!(names, [ENV_ASR, ENV_TTS]);
}

#[test]
fn fewest_in_flight_wins_then_env_then_name() {
    let env = ServiceNode::env(Kind::Tts, "http://e/v1");
    let mk = |name: &str| ServiceNode {
        id: NodeId::Db(Uuid::new_v4()),
        kind: Kind::Tts,
        name: name.into(),
        url: format!("http://{name}/v1"),
        status: NodeStatus::Active,
        token: None,
    };
    let (a, b) = (mk("a"), mk("b"));
    assert!(env.pick_key(0) < a.pick_key(0));
    assert!(a.pick_key(0) < b.pick_key(0));
    assert!(b.pick_key(0) < env.pick_key(1));
}
