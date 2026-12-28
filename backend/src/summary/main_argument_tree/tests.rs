use super::*;

fn transcript() -> Transcript {
    serde_json::from_str(include_str!(
        "../../../eval/main_argument_tree/fixtures/synthetic_transcript.json"
    ))
    .unwrap()
}
fn outline() -> Outline {
    serde_json::from_str(include_str!(
        "../../../eval/main_argument_tree/fixtures/synthetic_outline.json"
    ))
    .unwrap()
}
#[test]
fn main_argument_tree_valid_synthetic() {
    let tree = validate_and_build(&transcript(), &outline()).unwrap();
    assert_eq!(tree.root.node.id, "TEST-C0");
    assert_eq!(tree.node_count, 5);
    assert_eq!(tree.root.children.len(), 2);
    assert_eq!(
        tree.root.children[1].children[0].node.kind,
        NodeKind::IndependentJudgment
    );
    assert!(render_html(&tree).contains("尚無完整檢查遺漏方法"));
    assert!(render_html(&tree).contains("個人判斷／未定"));
    let mut saved = serde_json::to_value(&tree).unwrap();
    saved.as_object_mut().unwrap().remove("views");
    saved.as_object_mut().unwrap().remove("transitions");
    let old_tree: DisplayTree = serde_json::from_value(saved).unwrap();
    assert_eq!(old_tree.root.node.id, "TEST-C0");
    assert!(old_tree.transitions.is_empty());
}
#[test]
fn main_argument_tree_reject_missing_parent() {
    let mut data = outline();
    data.nodes[1].parent = Some("TEST-FAKE".into());
    assert!(validate_and_build(&transcript(), &data).is_err());
}
#[test]
fn main_argument_tree_reject_bad_quote() {
    let mut data = outline();
    data.nodes[1].evidence.push_str("不存在");
    assert!(validate_and_build(&transcript(), &data).is_err());
}
#[test]
fn main_argument_tree_reject_cycle() {
    let mut data = outline();
    data.nodes[1].parent = Some("TEST-J1".into());
    data.nodes[3].parent = Some("TEST-P1".into());
    assert!(validate_and_build(&transcript(), &data).is_err());
}
#[test]
fn main_argument_tree_accepts_explicit_position_change() {
    let input: Transcript = serde_json::from_value(serde_json::json!({
        "topic_id":"SHIFT", "motion":"Should exams be removed?", "rounds":[
            {"round":1,"ai_question":"", "user_answer":"All exams should be removed."},
            {"round":2,"ai_question":"Why?", "user_answer":"Projects show what I can do."},
            {"round":3,"ai_question":"What about foundational classes?", "user_answer":"I changed my mind: foundational classes should keep exams; applied classes can use projects."}
        ]
    })).unwrap();
    let raw = serde_json::json!({
        "topic_id":"SHIFT", "title":"Assessment", "nodes":[
            {"id":"SHIFT-H0","kind":"claim","label":"Original: remove all exams","source_round":1,"evidence":"All exams should be removed.","parent":null,"relation":null,"origin":"user"},
            {"id":"SHIFT-H1","kind":"premise","label":"Projects show competence","source_round":2,"evidence":"Projects show what I can do.","parent":"SHIFT-H0","relation":"support","origin":"user"},
            {"id":"SHIFT-C0","kind":"claim","label":"Current: keep exams for foundations","source_round":3,"evidence":"foundational classes should keep exams; applied classes can use projects.","parent":null,"relation":null,"origin":"user"}
        ],
        "views":[{"status":"original","root_id":"SHIFT-H0"},{"status":"current","root_id":"SHIFT-C0"}],
        "transitions":[{"from_root":"SHIFT-H0","to_root":"SHIFT-C0","source_round":3,"evidence":"I changed my mind: foundational classes should keep exams; applied classes can use projects.","label":"From universal removal to course-specific assessment"}]
    });
    let (_, tree) = parse_and_build(&input, &raw.to_string()).unwrap();
    assert_eq!(tree.root.node.id, "SHIFT-C0");
    assert_eq!(tree.original_root.as_ref().unwrap().node.id, "SHIFT-H0");
    assert_eq!(tree.transitions.len(), 1);
    assert_eq!(tree.views.len(), 2);
    let mut invalid: Outline = serde_json::from_value(raw).unwrap();
    invalid.views[0].root_id = "SHIFT-C0".into();
    assert_eq!(
        validate_and_build(&input, &invalid)
            .unwrap_err()
            .rule_code(),
        "views_mismatch"
    );
    invalid.views[0].root_id = "SHIFT-H0".into();
    invalid.transitions[0].evidence = "not in the dialogue".into();
    assert_eq!(
        validate_and_build(&input, &invalid)
            .unwrap_err()
            .rule_code(),
        "transition_quote_not_in_round"
    );
    invalid.transitions.clear();
    assert_eq!(
        validate_and_build(&input, &invalid)
            .unwrap_err()
            .rule_code(),
        "transition_mismatch"
    );
}
#[test]
fn main_argument_tree_reject_wrong_ai_origin() {
    let mut data = outline();
    data.nodes[1].origin = Origin::AssistantQuestionScenario;
    assert!(validate_and_build(&transcript(), &data).is_err());
}
type Mutation = Box<dyn FnOnce(&mut Outline)>;

fn rule_after(mutate: impl FnOnce(&mut Outline)) -> &'static str {
    let mut data = outline();
    mutate(&mut data);
    validate_and_build(&transcript(), &data)
        .expect_err("改壞的 outline 應該驗證失敗")
        .rule_code()
}

#[test]
fn main_argument_tree_reports_which_rule_rejected_the_output() {
    let cases: Vec<(&str, Mutation)> = vec![
        (
            "topic_id_mismatch",
            Box::new(|o| o.topic_id = "OTHER".into()),
        ),
        ("empty_title", Box::new(|o| o.title = "  ".into())),
        ("node_count", Box::new(|o| o.nodes.clear())),
        (
            "node_id_or_label",
            Box::new(|o| o.nodes[1].label = String::new()),
        ),
        (
            "source_round_out_of_range",
            Box::new(|o| o.nodes[1].source_round = 99),
        ),
        (
            "origin_kind_mismatch",
            Box::new(|o| o.nodes[1].origin = Origin::AssistantQuestionScenario),
        ),
        (
            "quote_not_in_round",
            Box::new(|o| o.nodes[1].evidence.push_str("不存在")),
        ),
        (
            "root_count",
            Box::new(|o| {
                o.nodes[1].parent = None;
                o.nodes[1].relation = None;
                o.nodes[2].parent = None;
                o.nodes[2].relation = None;
            }),
        ),
        (
            "root_shape",
            Box::new(|o| o.nodes[0].kind = NodeKind::Premise),
        ),
        (
            "parent_missing",
            Box::new(|o| o.nodes[1].parent = Some("TEST-FAKE".into())),
        ),
        (
            "parent_self_or_no_relation",
            Box::new(|o| o.nodes[1].relation = None),
        ),
        (
            "relation_kind_mismatch",
            Box::new(|o| o.nodes[1].relation = Some(Relation::Attack)),
        ),
        (
            "duplicate_independent_judgment",
            Box::new(|o| {
                o.nodes[4].kind = NodeKind::IndependentJudgment;
                o.nodes[4].relation = Some(Relation::Reflect);
                o.nodes[4].parent = Some("TEST-J1".into());
                o.nodes[4].source_round = o.nodes[3].source_round;
                o.nodes[4].evidence = o.nodes[3].evidence.clone();
            }),
        ),
        (
            "cycle",
            Box::new(|o| {
                o.nodes[1].parent = Some("TEST-J1".into());
                o.nodes[3].parent = Some("TEST-P1".into());
            }),
        ),
    ];
    for (expected, mutate) in cases {
        assert_eq!(rule_after(mutate), expected);
    }
}

#[test]
fn main_argument_tree_rule_codes_never_contain_model_text() {
    let mut data = outline();
    data.nodes[1].id = "TEST-SECRET-model-text".into();
    data.nodes[1].evidence = "secret-model-quote".into();
    let error = validate_and_build(&transcript(), &data).expect_err("應失敗");
    assert!(!error.rule_code().contains("secret"));
    assert!(!error.rule_code().contains("SECRET"));
    assert!(
        error
            .rule_code()
            .chars()
            .all(|c| c.is_ascii_lowercase() || c == '_')
    );
}

#[test]
fn main_argument_tree_reports_unparseable_output_as_output_json() {
    let error = parse_and_build(&transcript(), r#"{"private":"x"}"#).expect_err("應失敗");
    assert_eq!(error.rule_code(), "output_json");
}

#[test]
fn main_argument_tree_does_not_require_final_closure() {
    let tree = validate_and_build(&transcript(), &outline()).unwrap();
    assert_eq!(tree.root.children[1].children[0].node.source_round, 3);
    assert_eq!(
        tree.root.children[1].children[0].node.kind,
        NodeKind::IndependentJudgment
    );
}

#[test]
fn main_argument_tree_sanitizes_sensitive_input() {
    let mut input = transcript();
    input.rounds[0]
        .user_answer
        .push_str("，聯絡 student@example.com");
    let masked = sanitized_transcript(&input).unwrap();
    assert!(!masked.rounds[0].user_answer.contains("student@example.com"));
    assert!(masked.rounds[0].user_answer.contains("[EMAIL]"));
    assert_eq!(masked.rounds.len(), input.rounds.len());
}

#[test]
fn main_argument_tree_masks_text_before_json_escaping() {
    let mut input = transcript();
    let text =
        "第一行\nuser@example.com\r\n12345678A\t0912345678\n引號\"與路徑 C:\\notes\\file.txt 😀";
    let expected = "第一行\n[EMAIL]\r\n[STUDENT_ID]\t[PHONE]\n引號\"與路徑 C:\\notes\\file.txt 😀";
    input.motion = text.into();
    input.rounds[0].ai_question = text.into();
    input.rounds[0].user_answer = text.into();
    input.topic_id = "0912345678".into();
    for (i, round) in input.rounds.iter_mut().enumerate() {
        round.id = Some(format!("0912345678-R{:02}", i + 1));
    }
    let masked = sanitized_transcript(&input).unwrap();
    assert_eq!(masked.motion, expected);
    assert_eq!(masked.rounds[0].ai_question, expected);
    assert_eq!(masked.rounds[0].user_answer, expected);
    assert_eq!(masked.topic_id, input.topic_id);
    assert_eq!(masked.rounds[0].id, input.rounds[0].id);
    assert_eq!(input.rounds[0].user_answer, text);
    let encoded = serde_json::to_string(&masked).unwrap();
    let decoded: Transcript = serde_json::from_str(&encoded).unwrap();
    assert_eq!(decoded.rounds[0].user_answer, expected);
}

#[test]
fn main_argument_tree_masks_nested_metadata_without_changing_types() {
    let mut input = transcript();
    input.extra.insert(
        "metadata".into(),
        serde_json::json!({"contact":"\nuser@example.com", "items":["\t12345678A", 7, true, null]}),
    );
    input.rounds[0].extra.insert(
        "note".into(),
        serde_json::json!([{"contact":"\n0912345678"}]),
    );
    let masked = sanitized_transcript(&input).unwrap();
    assert_eq!(masked.extra["metadata"]["contact"], "\n[EMAIL]");
    assert_eq!(
        masked.extra["metadata"]["items"],
        serde_json::json!(["\t[STUDENT_ID]", 7, true, null])
    );
    assert_eq!(masked.rounds[0].extra["note"][0]["contact"], "\n[PHONE]");
    assert_eq!(input.extra["metadata"]["contact"], "\nuser@example.com");
}

#[test]
fn main_argument_tree_rejects_wrong_round_identifier() {
    let mut input = transcript();
    input.rounds[0].id = Some("TEST-R99".into());
    assert!(input.validate().is_err());
}

#[test]
fn main_argument_tree_reject_uncertain_as_support() {
    let mut data = outline();
    let uncertain = data.nodes.iter_mut().find(|n| n.id == "TEST-J1").unwrap();
    uncertain.relation = Some(Relation::Support);
    assert!(validate_and_build(&transcript(), &data).is_err());
}

#[test]
fn main_argument_tree_reject_precision_as_qualify() {
    let mut data = outline();
    let precise = data.nodes.iter_mut().find(|n| n.id == "TEST-PR1").unwrap();
    precise.relation = Some(Relation::Qualify);
    assert!(validate_and_build(&transcript(), &data).is_err());
}

#[test]
fn main_argument_tree_reject_nested_same_round_judgment() {
    let mut data = outline();
    let mut duplicated = data
        .nodes
        .iter()
        .find(|n| n.id == "TEST-J1")
        .unwrap()
        .clone();
    duplicated.id = "TEST-J2".into();
    duplicated.parent = Some("TEST-J1".into());
    data.nodes.push(duplicated);
    assert!(validate_and_build(&transcript(), &data).is_err());
}

#[test]
fn main_argument_tree_schema_contract() {
    let schema: Value = serde_json::from_str(OUTPUT_SCHEMA).unwrap();
    assert_eq!(schema["additionalProperties"], false);
    let fields = schema["properties"]["nodes"]["items"]["required"]
        .as_array()
        .unwrap();
    assert_eq!(fields.len(), 8);
    assert!(fields.iter().any(|v| v.as_str() == Some("parent")));
    assert!(fields.iter().any(|v| v.as_str() == Some("relation")));
    assert!(
        schema["properties"]["nodes"]["items"]["properties"]["kind"]["enum"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v.as_str() == Some("independent_judgment"))
    );
    assert_eq!(
        schema["properties"]["views"]["items"]["additionalProperties"],
        false
    );
    assert_eq!(
        schema["properties"]["transitions"]["items"]["additionalProperties"],
        false
    );
    for field in ["views", "transitions"] {
        assert!(
            schema["required"]
                .as_array()
                .unwrap()
                .iter()
                .any(|v| v.as_str() == Some(field))
        );
    }
    for language in ["zh-TW", "en", "es"] {
        let prompt = prompt_for(language);
        for field in ["nodes", "views", "transitions", "source_round", "evidence"] {
            assert!(prompt.contains(field), "{language}: {field}");
        }
        assert!(prompt_version_for(language).ends_with(language));
    }
}

mod responses_tests {
    use super::super::client::parse_reasoning_effort;
    use super::super::*;
    use serde_json::json;

    fn input() -> Transcript {
        serde_json::from_str(include_str!(
            "../../../eval/main_argument_tree/fixtures/synthetic_transcript.json"
        ))
        .unwrap()
    }
    fn response() -> Value {
        json!({"status":"completed","model":"test-model","output":[
            {"type":"reasoning","summary":[]},
            {"type":"message","role":"assistant","status":"completed","content":[
                {"type":"output_text","text":"{\"ok\":"},
                {"type":"output_text","text":"true}"}]}],
            "usage":{"input_tokens":10,"output_tokens":20,"total_tokens":30,
                "input_tokens_details":{"cached_tokens":2},
                "output_tokens_details":{"reasoning_tokens":8}}})
    }
    #[test]
    fn main_argument_tree_responses_adapter_preserves_contract() {
        let result = parse_response(&response(), "fallback", Some("req-test".into())).unwrap();
        assert_eq!(result.content, "{\"ok\":true}");
        assert_eq!(result.model, "test-model");
        assert_eq!(result.request_id.as_deref(), Some("req-test"));
        let usage = result.usage.unwrap();
        assert_eq!(usage["prompt_tokens"], 10);
        assert_eq!(usage["completion_tokens_details"]["reasoning_tokens"], 8);
    }
    #[test]
    fn main_argument_tree_responses_rejects_partial_refusal_and_empty() {
        for status in ["incomplete", "failed", "cancelled", "in_progress", "queued"] {
            let mut value = response();
            value["status"] = json!(status);
            assert!(parse_response(&value, "model", None).is_err());
        }
        let mut value = response();
        value["output"][1]["content"][1] = json!({"type":"refusal","refusal":"private"});
        assert!(parse_response(&value, "model", None).is_err());
        value["output"] = json!([{"type":"reasoning","summary":[]}]);
        assert!(parse_response(&value, "model", None).is_err());
        value = response();
        value["output"][1]["status"] = json!("incomplete");
        assert!(parse_response(&value, "model", None).is_err());
    }
    #[test]
    fn main_argument_tree_responses_request_and_effort() {
        for effort in [
            None,
            Some("none"),
            Some("minimal"),
            Some("low"),
            Some("medium"),
            Some("high"),
            Some("xhigh"),
            Some("max"),
        ] {
            let c = MainTreeClient {
                http: reqwest::Client::new(),
                base_url: "http://localhost/v1".into(),
                key: "test".into(),
                model: "test".into(),
                reasoning_effort: parse_reasoning_effort(effort).unwrap(),
            };
            let body = c.request_body(&input()).unwrap();
            assert_eq!(body["store"], false);
            assert_eq!(
                body["text"]["format"]["schema"],
                serde_json::from_str::<Value>(OUTPUT_SCHEMA).unwrap()
            );
            assert!(body.get("messages").is_none());
            assert!(body.get("response_format").is_none());
            assert_eq!(body["reasoning"]["effort"].as_str(), effort);
        }
        assert!(parse_reasoning_effort(Some("hihg")).is_err());
        assert_eq!(parse_reasoning_effort(Some(" ")).unwrap(), None);
    }
    #[test]
    fn main_argument_tree_chat_pairs_preceding_question_only() {
        let raw = json!({"id":"conversation-test","topic_id":null,"title":"工具使用","description":"如何平衡效率與責任？","generating":false, "student_name":"PRIVATE", "messages":[
            {"role":"student","content":"我支持。"},
            {"role":"ai","content":"為什麼？","question_type":"reason"},
            {"role":"student","content":"可以省時。"},
            {"role":"ai","content":"討論結束。","question_type":"wrap_up"}]});
        let result = parse_transcript(&raw.to_string()).unwrap();
        assert_eq!(result.topic_id, "conversation-test");
        assert_eq!(result.motion, "工具使用\n\n如何平衡效率與責任？");
        assert_eq!(result.rounds.len(), 2);
        assert_eq!(result.rounds[0].ai_question, "");
        assert_eq!(result.rounds[1].ai_question, "為什麼？");
        assert_eq!(result.rounds[1].extra["question_type"], "reason");
        assert!(!serde_json::to_string(&result).unwrap().contains("PRIVATE"));
    }

    #[test]
    fn main_argument_tree_chat_merges_adjacent_student_messages() {
        let raw = json!({"conversation_id":"C", "title":"工具使用", "messages":[
            {"role":"ai", "content":"理由？", "question_type":"reason"},
            {"role":"student", "content":"可以省時。"},
            {"role":"student", "content":"但必須檢查。"},
            {"role":"user", "content":"我再補充。"},
            {"role":"ai", "content":"怎麼檢查？", "question_type":"clarify"},
            {"role":"student", "content":"查證來源。"},
            {"role":"ai", "content":"結束。"}]});
        let input = parse_transcript(&raw.to_string()).unwrap();
        assert_eq!(input.rounds.len(), 2);
        assert_eq!(
            input.rounds[0].user_answer,
            "可以省時。\n但必須檢查。\n我再補充。"
        );
        assert_eq!(input.rounds[0].ai_question, "理由？");
        assert_eq!(input.rounds[0].extra["question_type"], "reason");
        assert_eq!(
            input.rounds[0].extra["source_message_indices"],
            json!([2, 3, 4])
        );
        assert_eq!(input.rounds[1].round, Some(2));
        assert_eq!(input.rounds[1].ai_question, "怎麼檢查？");
        assert_eq!(input.rounds[1].extra["question_type"], "clarify");
        assert_eq!(input.rounds[1].extra["source_message_indices"], json!([6]));
        let client = MainTreeClient {
            http: reqwest::Client::new(),
            base_url: "http://localhost/v1".into(),
            key: "test".into(),
            model: "test".into(),
            reasoning_effort: None,
        };
        let body = client.request_body(&input).unwrap();
        let sent: Value =
            serde_json::from_str(body["input"][0]["content"].as_str().unwrap()).unwrap();
        assert_eq!(
            sent["rounds"][0]["user_answer"],
            input.rounds[0].user_answer
        );
        assert!(sent["rounds"][0].get("source_message_indices").is_none());
    }

    #[test]
    fn main_argument_tree_chat_preserves_initial_fragments_and_ai_boundaries() {
        let raw = json!({"id":"C", "title":"T", "messages":[
            {"role":"user", "content":"同意。"},
            {"role":"student", "content":"同意。"},
            {"role":"assistant", "content":"為什麼？"},
            {"role":"ai", "content":"請舉例。", "question_type":"reason"},
            {"role":"student", "content":"因為\\n是兩個字元。"}]});
        let result = parse_transcript(&raw.to_string()).unwrap();
        assert_eq!(result.rounds.len(), 2);
        assert_eq!(result.rounds[0].ai_question, "");
        assert_eq!(result.rounds[0].user_answer, "同意。\n同意。");
        assert_eq!(
            result.rounds[0].extra["source_message_indices"],
            json!([1, 2])
        );
        assert_eq!(result.rounds[1].ai_question, "為什麼？\n請舉例。");
        assert_eq!(result.rounds[1].user_answer, "因為\\n是兩個字元。");
    }

    #[test]
    fn main_argument_tree_chat_rejects_ambiguous_or_invalid_input() {
        for messages in [
            json!([]),
            json!([{"role":"system","content":"x"}]),
            json!([{"role":"student","content":"a"},{"role":"student","content":" "}]),
        ] {
            assert!(
                parse_transcript(
                    &json!({"conversation_id":"C","title":"T","messages":messages}).to_string()
                )
                .is_err()
            );
        }
        let original = input();
        assert_eq!(
            parse_transcript(&serde_json::to_string(&original).unwrap())
                .unwrap()
                .rounds
                .len(),
            original.rounds.len()
        );
        let mut empty = original.clone();
        empty.rounds[0].ai_question.clear();
        assert!(empty.validate().is_ok());
        empty.rounds[1].ai_question.clear();
        assert!(empty.validate().is_err());
    }
}

mod transport_tests {
    use super::super::*;
    use axum::{Json, Router, routing::post};
    use std::time::Duration;

    #[tokio::test]
    async fn main_argument_tree_responses_http_to_original_tree() {
        let app = Router::new().route("/v1/responses", post(|Json(body): Json<Value>| async move {
            assert_eq!(body["reasoning"]["effort"], "high");
            assert_eq!(body["text"]["format"]["type"], "json_schema");
            let input:Value = serde_json::from_str(body["input"][0]["content"].as_str().unwrap()).unwrap();
            assert!(input.get("student_name").is_none());
            assert_eq!(input["rounds"][0]["round"],1);
            Json(serde_json::json!({"status":"completed","model":"mock",
                "output":[{"type":"reasoning","summary":[]},
                {"type":"message","role":"assistant","status":"completed","content":[
                    {"type":"output_text","text":include_str!("../../../eval/main_argument_tree/fixtures/synthetic_outline.json")}
                ]}]}))
        }));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let task = tokio::spawn(async move {
            axum::serve(listener, app).await.unwrap();
        });
        let client = MainTreeClient {
            http: reqwest::Client::builder()
                .timeout(Duration::from_secs(5))
                .build()
                .unwrap(),
            base_url: format!("http://{addr}/v1"),
            key: "test".into(),
            model: "mock".into(),
            reasoning_effort: Some("high".into()),
        };
        let mut input: Transcript = serde_json::from_str(include_str!(
            "../../../eval/main_argument_tree/fixtures/synthetic_transcript.json"
        ))
        .unwrap();
        input
            .extra
            .insert("student_name".into(), Value::String("PRIVATE".into()));
        let completion = client.complete(&input).await.unwrap();
        let (_, tree) =
            parse_and_build(&sanitized_transcript(&input).unwrap(), &completion.content).unwrap();
        assert_eq!(tree.node_count, 5);
        assert!(render_html(&tree).contains("尚無完整檢查遺漏方法"));
        task.abort();
    }
}
