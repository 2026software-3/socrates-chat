use std::{sync::Arc, time::Duration};

use async_trait::async_trait;
use futures_util::StreamExt;

use super::{
    key_pool::KeyPool,
    meta::{MAX_REASON_CHARS, meta_shape, turn_meta_shape},
    openai::{ChatBody, ChatMsg, ModelTarget},
    summary_prompts::{
        MAX_CLAIM_CHARS, MAX_CLAIM_HARD_CHARS, MAX_GROUP_NAME_HARD_CHARS, MAX_QUESTION_UNITS,
        MAX_STARTING_POINT_UNITS, clip_claim, clip_group_name, clip_units,
    },
    *,
};

#[test]
fn a_claim_without_a_position_is_recognized_in_every_language() {
    for claim in [
        "未明確表態",
        "「未明確表態」。",
        " No clear position. ",
        "no clear position",
        "Sin postura clara",
    ] {
        assert!(is_no_clear_claim(claim), "{claim}");
    }
    for claim in [
        "先自己想，再讓 AI 修飾",
        "視情況而定",
        "No clear position on X",
    ] {
        assert!(!is_no_clear_claim(claim), "{claim}");
    }
    assert_eq!(no_clear_claim("en"), "No clear position");
    assert_eq!(no_clear_claim("ja"), "未明確表態");
    for language in ["zh-TW", "en", "es"] {
        let prompt = build_summary_prompt("t", &[], language);
        assert!(prompt.contains(no_clear_claim(language)), "{language}");
    }
}

#[test]
fn parse_summary_requires_all_fields() {
    let ok = parse_summary("```json\n{\"stance\":\"拉桿\",\"reasons\":\"功利\"}\n```").unwrap();
    assert_eq!(ok.stance, "拉桿");
    assert_eq!(ok.reasons, "功利");
    assert_eq!(ok.claim, None);
    let extra = parse_summary(
        "{\"stance\":\"a\",\"reasons\":\"b\",\"claim\":\"該拉桿\",\"framework\":\"deontology\",\"scores\":{\"care\":1}}",
    )
    .unwrap();
    assert_eq!(extra.claim.as_deref(), Some("該拉桿"));
    for bad in [
        "",
        "no json",
        "{\"stance\":\"a\"}",
        "{\"stance\":\"a\",\"reasons\":\"  \"}",
        "{\"stance\":\"a\",\"reasons\":1}",
        "} reversed {",
    ] {
        assert!(parse_summary(bad).is_none(), "{bad}");
    }
}

fn turn(role: ChatRole, content: &str) -> ChatTurn {
    ChatTurn {
        role,
        content: content.into(),
    }
}

fn checked_key_question(quote: &str, turns: &[ChatTurn]) -> Option<String> {
    let raw = serde_json::json!({"stance": "a", "reasons": "b", "key_question": quote});
    parse_summary(&raw.to_string())
        .unwrap()
        .check_questions(turns)
        .key_question
}

#[test]
fn a_key_question_must_have_been_asked_by_the_facilitator() {
    let turns = [
        turn(ChatRole::User, "Why not save everyone?"),
        turn(
            ChatRole::Assistant,
            "You count lives.\nWould you  still pull it, if the one were a friend?",
        ),
        turn(
            ChatRole::Assistant,
            "Dices «salvar a más». ¿Salvar a más es siempre justo?",
        ),
        turn(
            ChatRole::Assistant,
            "真的嗎！？「公平」對你來說是什麼意思？",
        ),
        turn(
            ChatRole::Assistant,
            "If you value fairness, should everyone get an equal vote?",
        ),
        turn(ChatRole::Assistant, "你說要公平，那公平是什麼？"),
        turn(
            ChatRole::Assistant,
            "Let me ask again:\n  \"Is a lie ever kind?\"",
        ),
    ];
    for (quote, expected) in [
        (
            "Would you still pull it, if the one were a friend?",
            Some("Would you  still pull it, if the one were a friend?"),
        ),
        (
            "¿Salvar a más es siempre justo?",
            Some("¿Salvar a más es siempre justo?"),
        ),
        (
            "「公平」對你來說是什麼意思?",
            Some("「公平」對你來說是什麼意思？"),
        ),
        (
            "“Would you still pull it, if the one were a friend?”",
            Some("Would you  still pull it, if the one were a friend?"),
        ),
        ("Would you still pull it, if the one were a child?", None),
        ("ould you still pull it, if the one were a friend?", None),
        ("Why not save everyone?", None),
        ("You count lives.", None),
        ("？", None),
        ("should everyone get an equal vote?", None),
        ("那公平是什麼？", None),
        ("Is a lie ever kind?", Some("Is a lie ever kind?")),
    ] {
        assert_eq!(
            checked_key_question(quote, &turns).as_deref(),
            expected,
            "{quote}"
        );
    }
    assert_eq!(checked_key_question("Why?", &[]), None);
}

#[test]
fn a_take_away_question_must_not_copy_any_part_of_a_facilitator_turn() {
    let turns = [turn(
        ChatRole::Assistant,
        "If you value fairness, should everyone get an equal vote?",
    )];
    let take_away = |q: &str| {
        let raw = serde_json::json!({"stance": "a", "reasons": "b", "take_away_question": q});
        parse_summary(&raw.to_string())
            .unwrap()
            .check_questions(&turns)
            .take_away_question
    };
    assert_eq!(take_away("should everyone get an equal vote?"), None);
    assert_eq!(
        take_away("Is an equal vote always fair?").as_deref(),
        Some("Is an equal vote always fair?")
    );
}

#[test]
fn a_long_enough_quote_embedded_in_a_trajectory_field_counts_as_a_copy() {
    let turns = [
        turn(
            ChatRole::User,
            "I think we should always save the larger group of people.",
        ),
        turn(
            ChatRole::Assistant,
            "What do you think about the one person?",
        ),
        turn(ChatRole::User, "我覺得救五個人比救一個人好。"),
    ];
    let checked = |start: &str, question: &str| {
        let raw = serde_json::json!({
            "stance": "a", "reasons": "b", "starting_point": start, "take_away_question": question,
        });
        let s = parse_summary(&raw.to_string())
            .unwrap()
            .check_questions(&turns);
        (s.starting_point, s.take_away_question)
    };
    // 嵌進較長的句子裡：中文 8 字、英文 6 個詞以上的連續片段就算照抄。
    assert_eq!(
        checked(
            "The student said: I think we should always save the larger group.",
            "You said we should always save the larger group; why?",
        ),
        (None, None)
    );
    assert_eq!(
        checked(
            "學生表示：救五個人比救一個人好",
            "你說救五個人比救一個好，那價值呢？"
        ),
        (None, None)
    );
    // 一般改寫只共用關鍵詞或常見的問句開頭，不算照抄。
    assert_eq!(
        checked(
            "At first, the size of the group mattered most.",
            "What do you think makes a larger group count for more?",
        ),
        (
            Some("At first, the size of the group mattered most.".into()),
            Some("What do you think makes a larger group count for more?".into())
        )
    );
    assert_eq!(
        checked("一開始認為人多的一方該優先", "救五個人一定比較好嗎？"),
        (
            Some("一開始認為人多的一方該優先".into()),
            Some("救五個人一定比較好嗎？".into())
        )
    );
}

#[test]
fn trajectory_fields_are_dropped_instead_of_cut_when_they_do_not_fit() {
    let parse = |start: &str, question: &str| {
        let raw = serde_json::json!({
            "stance": "a", "reasons": "b", "starting_point": start, "take_away_question": question,
        });
        let s = parse_summary(&raw.to_string()).unwrap();
        (s.starting_point, s.take_away_question)
    };
    let words = |n: usize| vec!["wording"; n].join(" ");
    let (start, question) = parse(
        &words(MAX_STARTING_POINT_UNITS),
        &(words(MAX_QUESTION_UNITS) + "?"),
    );
    assert!(start.is_some() && question.is_some());
    let (start, question) = parse(
        &words(MAX_STARTING_POINT_UNITS + 1),
        &(words(MAX_QUESTION_UNITS + 1) + "?"),
    );
    assert_eq!((start, question), (None, None));
    assert_eq!(parse(&"x".repeat(5000), "No question here."), (None, None));
    assert_eq!(parse("", "？").1, None);
    for empty in ["null", "No clear position", "未明確表態"] {
        assert_eq!(parse(empty, "").0, None, "{empty}");
    }
}

#[test]
fn summary_prompts_ask_for_the_trajectory_and_allow_null_in_every_language() {
    for (language, too_short) in [
        ("zh-TW", "對話太短"),
        ("en", "too short"),
        ("es", "demasiado corta"),
    ] {
        let prompt = build_summary_prompt("t", &[], language);
        for expected in [
            "starting_point",
            "key_question",
            "take_away_question",
            too_short,
        ] {
            assert!(prompt.contains(expected), "{language}: {expected}");
        }
    }
}

#[test]
fn claim_limit_counts_words_for_space_separated_text() {
    let claim = ["wording"; 40].join(" ");
    let raw = format!("{{\"stance\":\"a\",\"reasons\":\"b\",\"claim\":\"{claim}\"}}");
    let got = parse_summary(&raw).unwrap().claim.unwrap();
    assert!(
        got.split(' ').all(|w| w == "wording"),
        "cut mid-word: {got}"
    );
    assert_eq!(got.split(' ').count(), 40);
    let long = ["wording"; 100].join(" ");
    let raw = format!("{{\"stance\":\"a\",\"reasons\":\"b\",\"claim\":\"{long}\"}}");
    let got = parse_summary(&raw).unwrap().claim.unwrap();
    assert!(
        got.split(' ').all(|w| w == "wording"),
        "cut mid-word: {got}"
    );
    assert_eq!(got.split(' ').count(), MAX_CLAIM_CHARS);
}

#[test]
fn unspaced_or_huge_words_cannot_get_past_the_character_caps() {
    let blob = "x".repeat(5000);
    let claim = clip_claim(&blob).unwrap();
    assert_eq!(claim.chars().count(), MAX_CLAIM_HARD_CHARS);
    let name = clip_group_name(&blob).unwrap();
    assert_eq!(name.chars().count(), MAX_GROUP_NAME_HARD_CHARS);
    let words = vec!["y".repeat(100); 24].join(" ");
    assert!(clip_group_name(&words).unwrap().chars().count() <= MAX_GROUP_NAME_HARD_CHARS);
    let raw = format!("{{\"group\":\"{words}\"}}");
    let parsed = parse_group_name(&raw, &[]).unwrap();
    assert!(parsed.chars().count() <= MAX_GROUP_NAME_HARD_CHARS);
    assert_eq!(parsed, parsed.trim());
    let raw = format!("{{\"stance\":\"a\",\"reasons\":\"b\",\"claim\":\"{blob}\"}}");
    let claim = parse_summary(&raw).unwrap().claim.unwrap();
    assert!(claim.chars().count() <= MAX_CLAIM_HARD_CHARS);
}

#[test]
fn normal_length_text_is_not_touched_by_the_character_caps() {
    let claim = ["wording"; 30].join(" ");
    assert_eq!(clip_claim(&claim).as_deref(), Some(claim.as_str()));
    let name = ["moral"; 12].join(" ");
    assert_eq!(clip_group_name(&name).as_deref(), Some(name.as_str()));
}

#[test]
fn group_name_limit_counts_words_for_space_separated_text() {
    let name = ["moral"; 12].join(" ");
    let raw = format!("{{\"group\":\"{name}\"}}");
    assert_eq!(parse_group_name(&raw, &[]).as_deref(), Some(name.as_str()));
    let raw = format!(
        "{{\"groups\":[{{\"name\":\"{name}\",\"members\":[1]}},{{\"name\":\"{name} x\",\"members\":[2]}}]}}"
    );
    let got = parse_regroup(&raw, 2).unwrap();
    assert_eq!(
        got.len(),
        2,
        "names must not be cut to the same prefix and merged"
    );
    assert_eq!(got[0].0, name);
}

#[test]
fn cjk_limits_still_count_characters() {
    assert_eq!(
        clip_units("長".repeat(200).as_str(), 60)
            .unwrap()
            .chars()
            .count(),
        60
    );
    assert_eq!(clip_units("該 拉桿", 3).as_deref(), Some("該 拉桿"));
}

#[test]
fn claim_is_optional_and_trimmed() {
    let with =
        parse_summary("{\"stance\":\"a\",\"reasons\":\"b\",\"claim\":\"  該拉桿  \"}").unwrap();
    assert_eq!(with.claim.as_deref(), Some("該拉桿"));
    let long = format!(
        "{{\"stance\":\"a\",\"reasons\":\"b\",\"claim\":\"{}\"}}",
        "長".repeat(200)
    );
    assert_eq!(
        parse_summary(&long).unwrap().claim.unwrap().chars().count(),
        MAX_CLAIM_CHARS
    );
    let blank = parse_summary("{\"stance\":\"a\",\"reasons\":\"b\",\"claim\":\"  \"}").unwrap();
    assert_eq!(blank.claim, None);
    assert_eq!(
        parse_summary("{\"stance\":\"a\",\"reasons\":\"b\"}")
            .unwrap()
            .claim,
        None
    );
}

#[test]
fn group_name_prefers_the_existing_spelling() {
    let existing = vec!["拉桿".to_string(), "Not pulling".to_string()];
    assert_eq!(
        parse_group_name("{\"group\":\" 拉桿 \"}", &existing).as_deref(),
        Some("拉桿")
    );
    assert_eq!(
        parse_group_name("```{\"group\":\"not PULLING\"}```", &existing).as_deref(),
        Some("Not pulling")
    );
    assert_eq!(
        parse_group_name("{\"group\":\"視情況而定\"}", &existing).as_deref(),
        Some("視情況而定")
    );
    for bad in ["", "no json", "{\"group\":\"  \"}", "{\"group\":1}"] {
        assert!(parse_group_name(bad, &existing).is_none(), "{bad}");
    }
}

#[test]
fn regroup_ignores_bad_indexes_and_merges_same_names() {
    let raw = "{\"groups\":[{\"name\":\"拉桿\",\"members\":[1,3,9,0]},{\"name\":\"不拉\",\"members\":[2,3]},{\"name\":\"拉桿\",\"members\":[4]},{\"name\":\"空\",\"members\":[]}]}";
    let groups = parse_regroup(raw, 4).unwrap();
    assert_eq!(
        groups,
        vec![
            ("拉桿".to_string(), vec![0, 2, 3]),
            ("不拉".to_string(), vec![1])
        ]
    );
    assert!(parse_regroup("{\"groups\":[]}", 4).is_none());
    assert!(parse_regroup("not json", 4).is_none());
}

#[test]
fn regroup_prompt_follows_the_requested_language() {
    let english = build_regroup_prompt(
        "The trolley problem",
        &["Pull the lever".to_string(), "Do not pull".to_string()],
        "en",
    );
    assert!(english.contains("Group these claims only in English"));

    let spanish = build_regroup_prompt(
        "El dilema del tranvía",
        &["Accionar la palanca".to_string()],
        "es",
    );
    assert!(spanish.contains("Agrupa estas afirmaciones únicamente en español"));
}

#[test]
fn transcript_labels_speakers() {
    let t = format_transcript(
        &[
            ChatTurn {
                role: ChatRole::User,
                content: "我拉桿".into(),
            },
            ChatTurn {
                role: ChatRole::Assistant,
                content: "為什麼？".into(),
            },
        ],
        "zh-TW",
    );
    assert_eq!(t, "學生：我拉桿\n\n引導者：為什麼？");
}

#[test]
fn transcript_separator_follows_the_same_fallback_as_the_labels() {
    let turns = [
        ChatTurn {
            role: ChatRole::User,
            content: "x".into(),
        },
        ChatTurn {
            role: ChatRole::Assistant,
            content: "y".into(),
        },
    ];
    assert_eq!(
        format_transcript(&turns, "en"),
        "Student: x\n\nFacilitator: y"
    );
    assert_eq!(
        format_transcript(&turns, "es"),
        "Estudiante: x\n\nFacilitador: y"
    );
    assert_eq!(
        format_transcript(&turns, "fr"),
        format_transcript(&turns, "zh-TW")
    );
    assert_eq!(format_transcript(&turns, "fr"), "學生：x\n\n引導者：y");
}

fn run(chunks: &[&str]) -> (String, String) {
    let mut s = MetaSplitter::default();
    let mut emitted = String::new();
    for c in chunks {
        emitted.push_str(&s.push(c));
    }
    let (rest, meta) = s.finish();
    emitted.push_str(&rest);
    (emitted, meta)
}

#[test]
fn splitter_streams_text_and_keeps_meta_private() {
    let (text, meta) = run(&[
        "你覺得",
        "什麼是正義？\n<<<ME",
        "TA>>>\n{\"advance\":",
        "false}",
    ]);
    assert_eq!(text, "你覺得什麼是正義？\n");
    assert_eq!(meta.trim(), "{\"advance\":false}");
}

#[test]
fn splitter_does_not_swallow_partial_delimiter_lookalikes() {
    let (text, meta) = run(&["a <<< b", " c"]);
    assert_eq!(text, "a <<< b c");
    assert!(meta.is_empty());
}

#[test]
fn splitter_handles_multibyte_boundaries() {
    let (text, _) = run(&["正義是什麼", "？<", "<<META>>>{}"]);
    assert_eq!(text, "正義是什麼？");
}

#[test]
fn parse_meta_accepts_valid_and_falls_back_on_garbage() {
    let m = parse_meta(
        "\n{\"question_type\":\"reason\",\"advance\":true,\"reason\":\" 已說明理由 \"}\n",
    );
    assert_eq!(m.question_type.as_deref(), Some("reason"));
    assert!(m.advance);
    assert_eq!(m.reason.as_deref(), Some("已說明理由"));
    let m = parse_meta("{\"question_type\":\"weird\",\"advance\":true}");
    assert_eq!(m.question_type, None);
    assert_eq!(m.reason, None);
    let m = parse_meta("} reversed {");
    assert!(!m.advance);
    let m = parse_meta("not json");
    assert_eq!(
        m,
        TurnMeta {
            exploration: None,
            question_type: None,
            advance: false,
            reason: None,
            dimensions: Default::default(),
            subject: Default::default(),
        }
    );
}

#[test]
fn meta_shape_lists_known_field_types_without_values() {
    let shape = meta_shape(
        r#"{"question_type":"秘密內容","answered_dimensions":null,"advance":"yes","學生原文":"不該出現"}"#,
    );
    assert_eq!(
        shape,
        "advance=string,answered_dimensions=null,question_type=string,other_keys=1"
    );
    assert!(!shape.contains("秘密"));
    assert!(!shape.contains("學生原文"));
    assert_eq!(meta_shape(""), "empty");
    assert_eq!(meta_shape("沒有 JSON 的文字"), "no_json");
    assert_eq!(meta_shape("{\"question_type\":"), "invalid_json");
    assert_eq!(meta_shape("[1,2]"), "no_json");
}

#[test]
fn splitter_reports_whether_the_delimiter_appeared() {
    let mut plain = MetaSplitter::default();
    plain.push("你怎麼看？");
    assert!(!plain.has_meta());
    let mut cut = MetaSplitter::default();
    cut.push("你怎麼看？\n<<<ME");
    cut.push("TA>>>");
    assert!(cut.has_meta());
    assert_eq!(cut.finish().1, "");
    assert_eq!(turn_meta_shape(false, ""), "no_delimiter");
    assert_eq!(turn_meta_shape(true, ""), "empty");
    assert_eq!(turn_meta_shape(true, "[1]"), "no_json");
}

#[test]
fn parse_meta_truncates_long_reason() {
    let long = "理".repeat(MAX_REASON_CHARS + 50);
    let m = parse_meta(&format!("{{\"advance\":false,\"reason\":\"{long}\"}}"));
    assert_eq!(m.reason.unwrap().chars().count(), MAX_REASON_CHARS);
}

#[test]
fn combined_final_chunk_keeps_text_usage_and_finish_signal() {
    let mut decoder = SseDecoder::default();
    let frame = serde_json::json!({"choices":[{"delta":{"content":"ok"},"finish_reason":"stop"}],"usage":{"prompt_tokens":11,"completion_tokens":7}});
    let items = decoder.push(format!("data: {frame}\n").as_bytes()).unwrap();
    assert_eq!(
        items,
        vec![
            SseItem::Delta("ok".into()),
            SseItem::Usage {
                input: Some(11),
                output: Some(7)
            },
            SseItem::FinishReason
        ]
    );
}

#[test]
fn sse_line_parsing() {
    assert_eq!(
        parse_sse_line("data: {\"choices\":[{\"delta\":{\"content\":\"嗨\"}}]}"),
        Ok(SseItem::Delta("嗨".to_string()))
    );
    assert_eq!(parse_sse_line("data: [DONE]"), Ok(SseItem::Done));
    assert_eq!(
        parse_sse_line("data: {\"choices\":[{\"delta\":{},\"finish_reason\":\"stop\"}]}"),
        Ok(SseItem::FinishReason)
    );
    assert_eq!(
        parse_sse_line("data: {\"choices\":[{\"delta\":{}}]}"),
        Ok(SseItem::Ignore)
    );
    assert_eq!(parse_sse_line(": keep-alive"), Ok(SseItem::Ignore));
    assert_eq!(parse_sse_line("data: {oops"), Err(AiError::unclassified()));
}

#[test]
fn reasoning_deltas_parse_as_reasoning_without_their_text() {
    assert_eq!(
        parse_sse_line(
            "data: {\"choices\":[{\"delta\":{\"content\":\"\",\"reasoning\":\"想一下\"}}]}"
        ),
        Ok(SseItem::Reasoning)
    );
    assert_eq!(
        parse_sse_line("data: {\"choices\":[{\"delta\":{\"reasoning_content\":\"想一下\"}}]}"),
        Ok(SseItem::Reasoning)
    );
    assert_eq!(
        parse_sse_line("data: {\"choices\":[{\"delta\":{\"reasoning\":\"\"}}]}"),
        Ok(SseItem::Ignore)
    );
}

#[test]
fn diagnostic_class_never_changes_whether_an_error_is_a_capacity_error() {
    use crate::observability::diagnostics::Failure;
    assert_eq!(
        parse_sse_line(
            "data: {\"error\":{\"code\":429,\"type\":\"insufficient_quota\",\"message\":\"x\"}}"
        ),
        Ok(SseItem::Error {
            capacity: true,
            class: Some(Failure::QuotaExceeded),
        })
    );
    assert_eq!(
        parse_sse_line("data: {\"error\":{\"code\":401,\"message\":\"x\"}}"),
        Ok(SseItem::Error {
            capacity: false,
            class: Some(Failure::InvalidKey),
        })
    );
}

#[test]
fn error_chunks_are_classified_as_capacity_errors_or_other_errors() {
    let err = |code: u32, msg: &str| {
        format!("data: {{\"choices\":[],\"error\":{{\"code\":{code},\"message\":\"{msg}\"}}}}")
    };
    let capacity = Ok(SseItem::Error {
        capacity: true,
        class: None,
    });
    let other = Ok(SseItem::Error {
        capacity: false,
        class: None,
    });
    // 實測：NVIDIA 的並發上限用 HTTP 200 加 502 ResourceExhausted 的區塊送出
    assert_eq!(
        parse_sse_line(&err(
            502,
            "Upstream error from Nvidia: ResourceExhausted: Worker local total request limit reached (16/16)"
        )),
        capacity
    );
    assert_eq!(parse_sse_line(&err(503, "RESOURCE_EXHAUSTED")), capacity);
    assert_eq!(parse_sse_line(&err(500, "resource exhausted")), capacity);
    assert_eq!(parse_sse_line(&err(429, "slow down")), capacity);
    assert_eq!(parse_sse_line(&err(502, "Upstream error: Internal")), other);
    assert_eq!(parse_sse_line(&err(400, "bad request")), other);
    assert_eq!(
        parse_sse_line("data: {\"choices\":[],\"error\":{\"message\":\"boom\"}}"),
        other
    );
    assert_eq!(
        parse_sse_line("data: {\"choices\":[{\"delta\":{\"content\":\"嗨\"}}],\"error\":null}"),
        Ok(SseItem::Delta("嗨".to_string()))
    );
}

#[test]
fn decoder_handles_multibyte_char_split_across_chunks() {
    let line = "data: {\"choices\":[{\"delta\":{\"content\":\"正義\"}}]}\n";
    let bytes = line.as_bytes();
    let cut = line.find('正').unwrap() + 1;
    let mut d = SseDecoder::default();
    assert_eq!(d.push(&bytes[..cut]), Ok(vec![]));
    assert_eq!(
        d.push(&bytes[cut..]),
        Ok(vec![SseItem::Delta("正義".to_string())])
    );
}

#[test]
fn decoder_rejects_invalid_utf8_and_bad_json() {
    let mut d = SseDecoder::default();
    assert_eq!(d.push(b"data: \xff\xfe\n"), Err(AiError::unclassified()));
    let mut d = SseDecoder::default();
    assert_eq!(d.push(b"data: {oops\n"), Err(AiError::unclassified()));
}

#[test]
fn prompt_reflects_stage_and_wrap_up() {
    let c = PromptContext {
        title: "T",
        guiding_questions: &[],
        stage: 2,
        turn: 3,
        wrap_up_turn: 15,
        language: "zh-TW",
    };

    let p = build_system_prompt(&c);

    assert!(p.contains("討論題目：T"));
    assert!(
        !p.contains("題目說明"),
        "題目說明已由引導問題取代（S-04.8）"
    );
    assert!(p.contains("第 2 階段「論證」"));
    assert!(!p.contains("開始引導學生整理"));

    for question_type in [
        "clarify",
        "reason",
        "assumption",
        "counterexample",
        "perspective",
        "wrap_up",
    ] {
        assert!(
            p.contains(&format!("- {question_type}：")),
            "缺少追問類型定義：{question_type}"
        );
    }

    for rule in [
        "再根據實際追問標記 question_type",
        "不得依目前階段、學生缺少什麼，或單一疑問詞分類",
        "權衡相互衝突的價值、利益",
        "要求學生判斷原有原則在該情境下是否仍成立",
        "檢查學生論證中已使用的前提、概括或推論是否可靠",
    ] {
        assert!(p.contains(rule), "缺少分類規則：{rule}");
    }

    assert!(p.contains(META_DELIM));
    assert!(p.contains("JSON 必須包含 question_type、advance、reason"));
    assert!(p.contains("不得省略第二或第三部分"));

    assert!(p.contains("學生截至目前已完成的思考"));

    let p = build_system_prompt(&PromptContext { turn: 15, ..c });

    assert!(p.contains("開始引導學生整理"));
}

#[test]
fn dialogue_prompts_localize_the_rules_not_just_the_output_instruction() {
    let context = PromptContext {
        title: "T",
        guiding_questions: &[],
        stage: 1,
        turn: 1,
        wrap_up_turn: 15,
        language: "en",
    };
    let english = build_system_prompt(&context);
    assert!(english.contains("Rules:"));
    assert!(english.contains("Stage 1 — Clarification"));
    assert!(!english.contains("規則："));

    let spanish = build_system_prompt(&PromptContext {
        language: "es",
        ..context
    });
    assert!(spanish.contains("Reglas:"));
    assert!(spanish.contains("Etapa 1: Aclaración"));
    assert!(!spanish.contains("規則："));

    assert!(!build_group_assign_prompt("T", &[], "en").contains("目前"));
    assert!(!build_group_assign_prompt("T", &[], "es").contains("目前"));
}

#[test]
fn prompt_reads_typos_and_speech_transcripts_by_meaning_in_every_language() {
    let context = PromptContext {
        title: "T",
        guiding_questions: &[],
        stage: 1,
        turn: 1,
        wrap_up_turn: 15,
        language: "zh-TW",
    };
    for (language, rules) in [
        (
            "zh-TW",
            [
                "可能來自打字或語音辨識",
                "依最合理的原意理解",
                "不指出、糾正或評論錯字、贅詞與標點",
                "才用一個簡短問題請學生確認原意",
            ],
        ),
        (
            "en",
            [
                "may be typed or come from speech recognition",
                "most plausible intended meaning",
                "Do not point out, correct, or comment on typos",
                "ask one short question to confirm what the student meant",
            ],
        ),
        (
            "es",
            [
                "pueden escribirse o provenir del reconocimiento de voz",
                "significado más plausible",
                "No señales, corrijas ni comentes errores",
                "haz una pregunta breve para confirmar lo que quiso decir",
            ],
        ),
    ] {
        let p = build_system_prompt(&PromptContext {
            language,
            ..context
        });
        for rule in rules {
            assert!(p.contains(rule), "{language} 缺少輸入理解規則：{rule}");
        }
    }
}

#[test]
fn stage_3_needs_a_concrete_counterexample_and_replies_stay_short_in_every_language() {
    let prompt = |language, stage| {
        build_system_prompt(&PromptContext {
            title: "T",
            guiding_questions: &[],
            stage,
            turn: 5,
            wrap_up_turn: 15,
            language,
        })
    };
    for (language, concrete, not_converged, recap, pickup, switch, follow) in [
        (
            "zh-TW",
            "具體反例或對立觀點被提出",
            "以下情況不算收斂",
            "回顧不超過三句",
            "不空泛稱讚",
            "換一個角度的具體情境",
            "順著學生的想法",
        ),
        (
            "en",
            "concrete counterexamples or opposing views from different angles have been put forward",
            "These do not count as convergence",
            "No more than three sentences",
            "no empty praise",
            "a concrete case from a different angle",
            "Follow the student's thinking",
        ),
        (
            "es",
            "contraejemplos o perspectivas opuestas concretos desde ángulos distintos",
            "Esto no cuenta como convergencia",
            "No más de tres frases",
            "sin elogios vacíos",
            "un caso concreto desde otro ángulo",
            "Sigue el pensamiento del estudiante",
        ),
    ] {
        let stage3 = prompt(language, 3);
        for needle in [concrete, not_converged, recap, switch, follow] {
            assert!(
                stage3.contains(needle),
                "{language} 第 3 階段缺少：{needle}"
            );
        }
        for stage in 1..=3 {
            assert!(
                prompt(language, stage).contains(pickup),
                "{language} 第 {stage} 階段缺少承接長度限制"
            );
        }
    }
}

#[test]
fn chat_body_sends_reasoning_effort_only_when_it_is_set() {
    let messages = [ChatMsg {
        content: "hi",
        role: "user",
    }];
    let body = |reasoning_effort| {
        serde_json::to_string(&ChatBody {
            messages: &messages,
            model: "m",
            reasoning_effort,
            stream: true,
            stream_options: None,
        })
        .unwrap()
    };
    assert_eq!(
        body(Some("high")),
        r#"{"messages":[{"content":"hi","role":"user"}],"model":"m","reasoning_effort":"high","stream":true}"#
    );
    assert_eq!(
        body(None),
        r#"{"messages":[{"content":"hi","role":"user"}],"model":"m","stream":true}"#
    );
}

#[test]
fn early_stages_have_two_fixed_conditions_and_advance_when_met_in_every_language() {
    // 小模型會自創額外條件而原地打轉（實測第 1 階段四回合都不晉級）：通過條件寫死為兩個，
    // 達成即 advance=true 並改問下一階段，且不得追問機制與細節。三種語言一致（S-12.1）。
    for (language, no_extra, met, example) in [
        (
            "zh-TW",
            "不要自創額外條件",
            "advance 必須為 true",
            "條件達成就晉級",
        ),
        (
            "en",
            "Do not invent extra conditions",
            "advance must be true",
            "moving on once the conditions are met",
        ),
        (
            "es",
            "No inventes condiciones adicionales",
            "advance debe ser true",
            "avance cuando se cumplen las condiciones",
        ),
    ] {
        for stage in [1, 2] {
            let p = build_system_prompt(&PromptContext {
                title: "T",
                guiding_questions: &[],
                stage,
                turn: 3,
                wrap_up_turn: 15,
                language,
            });
            for needle in [no_extra, met, example] {
                assert!(
                    p.contains(needle),
                    "{language} 第 {stage} 階段缺少：{needle}"
                );
            }
        }
    }
}

#[test]
fn prompt_speaks_as_socrates_in_the_first_person_in_every_language() {
    for (language, persona, feign, no_meta, one_question, pickup) in [
        (
            "zh-TW",
            "你就是蘇格拉底",
            "假裝無知",
            "不說「作為 AI」",
            "每次回覆只問一個問題",
            "先用一兩句話具體承接學生剛說的話",
        ),
        (
            "en",
            "You are Socrates of Athens",
            "Feign ignorance",
            "never say “as an AI",
            "Ask exactly one question",
            "pick up what the student just said in one or two sentences",
        ),
        (
            "es",
            "Eres Sócrates de Atenas",
            "Finge ignorancia",
            "nunca digas «como IA»",
            "Haz exactamente una pregunta",
            "recoge en una o dos frases lo que el estudiante acaba de decir",
        ),
    ] {
        let p = build_system_prompt(&PromptContext {
            title: "T",
            guiding_questions: &[],
            stage: 1,
            turn: 1,
            wrap_up_turn: 15,
            language,
        });
        for needle in [persona, feign, no_meta, one_question, pickup] {
            assert!(p.contains(needle), "{language} 缺少：{needle}");
        }
    }
}

#[test]
fn prompt_has_convergence_and_turn_limit_override_in_every_language() {
    let at = |language, stage, turn| {
        build_system_prompt(&PromptContext {
            title: "T",
            guiding_questions: &[],
            stage,
            turn,
            wrap_up_turn: 15,
            language,
        })
    };
    for (language, converge, ban, limit) in [
        (
            "zh-TW",
            "收斂條件判定標準",
            "禁止反例套娃",
            "回合上限最高優先級覆蓋",
        ),
        (
            "en",
            "Convergence criteria",
            "stacking counterexamples",
            "Turn limit overrides everything",
        ),
        (
            "es",
            "Criterios de convergencia",
            "apilar contraejemplos",
            "límite de turnos prevalece",
        ),
    ] {
        let stage3 = at(language, 3, 5);
        assert!(stage3.contains(converge), "{language} 缺少收斂條件");
        assert!(stage3.contains(ban), "{language} 缺少禁止反例套娃");
        assert!(
            !stage3.contains(limit),
            "{language} 未達回合上限不應出現上限覆蓋"
        );
        for stage in 1..=3 {
            let p = at(language, stage, 15);
            assert!(
                p.contains(limit),
                "{language} 第 {stage} 階段達上限缺少覆蓋"
            );
            assert!(
                !p.contains(ban),
                "{language} 達上限後不應再帶入第 3 階段規則"
            );
        }
    }
}

#[test]
fn stage_three_needs_two_distinct_counterexamples_in_every_language() {
    let at = |language, stage, turn| {
        build_system_prompt(&PromptContext {
            title: "T",
            guiding_questions: &[],
            stage,
            turn,
            wrap_up_turn: 15,
            language,
        })
    };
    for (language, two, one_not_enough, how_to_count) in [
        (
            "zh-TW",
            "至少兩個角度不同的具體反例或對立觀點",
            "【只回應一個不算收斂】",
            "【計數方式】",
        ),
        (
            "en",
            "at least two concrete counterexamples or opposing views from different angles",
            "[One response is not enough]",
            "[How to count]",
        ),
        (
            "es",
            "al menos dos contraejemplos o perspectivas opuestas concretos desde ángulos distintos",
            "[Una sola respuesta no basta]",
            "[Cómo contar]",
        ),
    ] {
        let stage3 = at(language, 3, 5);
        assert!(stage3.contains(two), "{language} 缺少至少兩個反例的條件");
        assert!(
            stage3.contains(one_not_enough),
            "{language} 缺少只回應一個不算收斂"
        );
        assert!(
            stage3.contains(how_to_count),
            "{language} 缺少計數方式（同一則訊息的多個情境只算一個）"
        );
        for stage in 1..=2 {
            let p = at(language, stage, 3);
            assert!(
                !p.contains(two),
                "{language} 第 {stage} 階段不應帶入第 3 階段的兩個反例條件"
            );
        }
        assert!(
            !at(language, 3, 15).contains(two),
            "{language} 達上限後不應再要求第二個反例"
        );
    }
}

#[test]
fn replies_are_two_to_four_sentences_in_every_language() {
    for (language, length, old_pickup) in [
        ("zh-TW", "整體約兩到四句", "承接最多半句"),
        ("en", "two to four sentences", "at most half a sentence"),
        ("es", "de dos a cuatro frases", "como máximo media frase"),
    ] {
        let p = build_system_prompt(&PromptContext {
            title: "T",
            guiding_questions: &[],
            stage: 2,
            turn: 3,
            wrap_up_turn: 15,
            language,
        });
        assert!(p.contains(length), "{language} 缺少兩到四句的長度規則");
        assert!(!p.contains(old_pickup), "{language} 不應再限制承接只有半句");
    }
}

#[test]
fn prompt_makes_replies_listenable_and_handles_cut_off_speech_in_every_language() {
    let context = PromptContext {
        title: "T",
        guiding_questions: &[],
        stage: 2,
        turn: 2,
        wrap_up_turn: 15,
        language: "zh-TW",
    };
    for (language, rules) in [
        (
            "zh-TW",
            [
                "回覆可能會以語音朗讀給學生聽",
                "不使用 Markdown、條列、編號、表格、表情符號、網址",
                "學生還沒說完時就送出",
                "簡短請學生把剛才的想法說完",
                "停頓、贅詞或句子簡短不代表沒說完",
            ],
        ),
        (
            "en",
            [
                "may be read aloud to the student",
                "Do not use Markdown, bullet points, numbering, tables, emoji, URLs",
                "before the student has finished speaking",
                "briefly ask the student to finish the thought",
                "do not mean the student is unfinished",
            ],
        ),
        (
            "es",
            [
                "puede leerse en voz alta al estudiante",
                "No uses Markdown, viñetas, numeración, tablas, emojis, URL",
                "antes de que el estudiante termine de hablar",
                "pide brevemente al estudiante que termine la idea",
                "no significan que no haya terminado",
            ],
        ),
    ] {
        let p = build_system_prompt(&PromptContext {
            language,
            ..context
        });
        for rule in rules {
            assert!(p.contains(rule), "{language} 缺少語音對話規則：{rule}");
        }
    }
    assert_eq!(rules_version("en"), "v1.25/en");
    assert_eq!(rules_version("es"), "v1.25/es");
}

#[test]
fn closing_means_ending_without_a_question_in_every_language() {
    // 收尾是直接結束討論：提示不能再叫模型向學生確認或提議，結束指令要在輸出格式之後（最後讀到）
    for (language, marker, forbidden) in [
        (
            "zh-TW",
            "當前最高優先指令",
            ["是否符合學生的想法", "向學生確認"],
        ),
        (
            "en",
            "Highest-priority instruction now",
            ["ask whether this matches", "check that it reflects"],
        ),
        (
            "es",
            "Instrucción de máxima prioridad ahora",
            ["le preguntas si refleja", "compruebas que lo refleja"],
        ),
    ] {
        let context = |turn| PromptContext {
            title: "T",
            guiding_questions: &[],
            stage: 3,
            turn,
            wrap_up_turn: 15,
            language,
        };
        let closing = build_system_prompt(&context(15));
        let at = closing.find(marker).unwrap_or_else(|| panic!("{language}"));
        assert!(at > closing.find(META_DELIM).unwrap(), "{language}");
        assert!(!closing[at..].contains('{'), "{language}");
        assert!(closing[at..].contains("wrap_up"), "{language}");
        for phrase in forbidden {
            assert!(!closing.contains(phrase), "{language}: {phrase}");
        }
        assert!(
            !build_system_prompt(&context(14)).contains(marker),
            "{language}"
        );
        assert!(
            closing_instruction(language).contains("wrap_up"),
            "{language}"
        );
    }
}

struct SlowStart(std::time::Duration);

#[async_trait]
impl AiProvider for SlowStart {
    async fn stream_chat(&self, _: AiRequest) -> Result<AiStream, AiError> {
        let delay = self.0;
        Ok(futures_util::stream::once(async move {
            tokio::time::sleep(delay).await;
            Ok(AiChunk::Text("{}".to_string()))
        })
        .boxed())
    }
}

fn any_request() -> AiRequest {
    AiRequest {
        system: String::new(),
        messages: vec![],
    }
}

#[tokio::test]
async fn collect_waits_for_a_slow_first_chunk_within_the_total_limit() {
    let ai = SlowStart(std::time::Duration::from_millis(300));
    let text = collect_background(&ai, any_request(), std::time::Duration::from_secs(2)).await;
    assert_eq!(text.unwrap(), "{}");
}

#[tokio::test]
async fn collect_fails_past_the_total_limit() {
    let ai = SlowStart(std::time::Duration::from_secs(2));
    let text = collect_background(&ai, any_request(), std::time::Duration::from_millis(200)).await;
    assert!(text.is_err());
}

#[tokio::test]
async fn local_usage_is_read_after_finish_reason_and_scoped_to_each_request() {
    use axum::{Json, Router, http::header, routing::post};
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let app=Router::new().route("/chat/completions",post(|Json(body):Json<serde_json::Value>|async move {
        assert_eq!(body["stream_options"]["include_usage"],true);
        ([(header::CONTENT_TYPE,"text/event-stream")],"data: {\"choices\":[{\"delta\":{\"content\":\"ok\"}}]}\ndata: {\"choices\":[{\"delta\":{},\"finish_reason\":\"stop\"}]}\ndata: {\"choices\":[],\"usage\":{\"prompt_tokens\":11,\"completion_tokens\":7}}\ndata: [DONE]\n")
    }));
    let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    let keys = Arc::new(KeyPool::new(vec!["synthetic-test-key".into()]).unwrap());
    let mut ai = OpenAiProvider::new(&url, keys, "synthetic-model");
    ai.http = reqwest::Client::builder().no_proxy().build().unwrap();
    let (result, trace) = crate::observability::diagnostics::traced_usage(
        collect_background(&ai, any_request(), Duration::from_secs(5)),
        true,
    )
    .await;
    assert_eq!(result.unwrap(), "ok");
    assert_eq!(trace.requests, 1);
    let usage = trace.usage.unwrap();
    assert_eq!((usage.input, usage.output), (Some(11), Some(7)));
    let (_, other) = crate::observability::diagnostics::traced_usage(async {}, true).await;
    assert!(other.usage.is_none());
    assert_eq!(other.requests, 0);
    server.abort();
}

#[tokio::test]
async fn into_stream_inherits_trace_context_and_parent_spans_on_fallback() {
    use axum::{Json, Router, http::header, response::IntoResponse, routing::post};
    use serde_json::Value;
    use tracing::Instrument;

    let captured = crate::observability::logging::Captured::default();
    let subscriber = crate::observability::logging::json_subscriber()
        .with_env_filter(crate::observability::logging::env_filter(Some("info")))
        .with_writer(captured.clone())
        .finish();
    let _guard = tracing::subscriber::set_default(subscriber);

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base_url = format!("http://{}", listener.local_addr().unwrap());
    let app = Router::new().route(
        "/chat/completions",
        post(|Json(body): Json<Value>| async move {
            let sse = if body["model"] == "primary-model" {
                "data: {\"choices\":[],\"error\":{\"code\":429,\"message\":\"ResourceExhausted\"}}\n\n"
            } else {
                "data: {\"choices\":[{\"delta\":{\"content\":\"ok\"}}]}\ndata: [DONE]\n\n"
            };
            ([(header::CONTENT_TYPE, "text/event-stream")], sse).into_response()
        }),
    );
    let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });

    let keys = Arc::new(KeyPool::new(vec!["synthetic-ai-key".into()]).unwrap());
    let provider = OpenAiProvider {
        http: reqwest::Client::builder().no_proxy().build().unwrap(),
        base_url,
        targets: vec![
            ModelTarget {
                model: "primary-model".into(),
                keys: keys.clone(),
            },
            ModelTarget {
                model: "fallback-model".into(),
                keys: Arc::new(keys.fork()),
            },
        ],
        reasoning_effort: None,
    };

    let root_trace = crate::observability::telemetry::TraceContext::new_root();
    let expected_trace_id = root_trace.trace_id.clone();
    let req_id = uuid::Uuid::new_v4().to_string();
    let expected_req_id = req_id.clone();
    let root_span = tracing::info_span!(
        "http_request",
        request_id = %req_id,
        trace_id = %root_trace.trace_id,
        span_id = %root_trace.span_id,
        method = "POST",
        route = "/api/conversations/{id}/messages"
    );

    let output = crate::error::REQUEST_ID
        .scope(
            req_id,
            crate::observability::telemetry::scope_trace(
                root_trace,
                async {
                    crate::observability::telemetry::in_component_span(
                        "ai",
                        "reply_generation",
                        async {
                            let mut stream = provider
                                .stream_chat(any_request())
                                .await
                                .expect("initial stream opens");
                            let mut text = String::new();
                            while let Some(chunk) = stream.next().await {
                                if let AiChunk::Text(chunk) = chunk.expect("fallback succeeds") {
                                    text.push_str(&chunk);
                                }
                            }
                            text
                        },
                    )
                    .await
                }
                .instrument(root_span),
            ),
        )
        .await;

    server.abort();
    assert_eq!(output, "ok");

    let out = captured.text();
    let entries: Vec<Value> = out
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    let capacity_warn = entries
        .iter()
        .find(|e| {
            e["fields"]["message"]
                == "AI model reported a capacity error before any content, trying the next model"
        })
        .expect("capacity fallback warning inside spawned pump");
    let fallback_warn = entries
        .iter()
        .find(|e| e["fields"]["message"] == "AI request served by a fallback model")
        .expect("fallback served warning inside spawned pump");

    for entry in [capacity_warn, fallback_warn] {
        assert_eq!(entry["level"], "WARN");
        assert_eq!(entry["span"]["component"], "ai");
        assert_eq!(entry["span"]["operation"], "reply_generation");
        assert_eq!(entry["span"]["trace_id"], expected_trace_id);
        assert_eq!(entry["span"]["request_id"], expected_req_id);
        assert!(entry["span"]["span_id"].is_string());
        let spans = entry["spans"].as_array().expect("inherited parent spans");
        assert_eq!(spans.len(), 2);
        assert_eq!(spans[0]["name"], "http_request");
        assert_eq!(spans[1]["name"], "component");
        assert_eq!(spans[1]["component"], "ai");
    }
}

#[cfg(test)]
mod guiding_question_prompt_tests {
    use super::super::*;

    fn context<'a>(language: &'a str, questions: &'a [String]) -> PromptContext<'a> {
        PromptContext {
            title: "T",
            guiding_questions: questions,
            stage: 1,
            turn: 1,
            wrap_up_turn: 15,
            language,
        }
    }

    #[test]
    fn every_language_lists_the_questions_in_order_as_background_not_a_script() {
        let questions = vec!["Q1".to_string(), "Q2".to_string()];
        for (language, marker) in [
            ("zh-TW", "不是追問腳本"),
            ("en", "not a script"),
            ("es", "no un guion"),
        ] {
            let prompt = build_system_prompt(&context(language, &questions));
            assert!(prompt.contains("1. Q1\n2. Q2"), "{language}");
            assert!(prompt.contains(marker), "{language}");
        }
    }

    #[test]
    fn no_questions_means_no_section_in_any_language() {
        for language in ["zh-TW", "en", "es"] {
            let prompt = build_system_prompt(&context(language, &[]));
            assert!(!prompt.contains("1. "), "{language}");
            assert_eq!(guiding_questions_inline(language, &[]), "");
        }
    }

    #[test]
    fn the_summary_prompt_mentions_the_questions_after_the_title() {
        let questions = vec!["Q1".to_string(), "Q2".to_string()];
        assert!(
            build_summary_prompt("題", &questions, "zh-TW").contains("「題」（引導問題：Q1；Q2）")
        );
        assert!(
            build_summary_prompt("T", &questions, "en")
                .contains("\"T\" (guiding questions: Q1; Q2).")
        );
        assert!(
            build_summary_prompt("T", &questions, "es").contains("«T» (preguntas guía: Q1; Q2).")
        );
        assert!(!build_summary_prompt("題", &[], "zh-TW").contains("引導問題"));
    }
}
