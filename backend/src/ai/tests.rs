use super::{
    meta::{MAX_REASON_CHARS, meta_shape, turn_meta_shape},
    summary_prompts::{
        MAX_CLAIM_CHARS, MAX_CLAIM_HARD_CHARS, MAX_GROUP_NAME_HARD_CHARS, MAX_QUESTION_UNITS,
        MAX_STARTING_POINT_UNITS, clip_claim, clip_group_name, clip_units,
    },
    *,
};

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
