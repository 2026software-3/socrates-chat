#![no_main]
//! 模型輸出是不可信的輸入：可能不照格式，也會切在任何字元之間。
//! 輸入格式：第一行是 `<檢查名稱> <切段方式>`，其餘是模型輸出（`pii` 則是使用者文字）。
//! 切段方式是一個整數，決定串流怎麼切；同一段文字怎麼切都要得到相同結果。

use std::sync::{Arc, LazyLock, Mutex};

use async_trait::async_trait;
use libfuzzer_sys::{Corpus, fuzz_target};
use serde_json::Value;
use socrates_chat_backend::{
    ai::{
        AiError, AiProvider, AiRequest, AiStream, ChatRole, ChatTurn,
        json_reply::ReplySplitter,
        lang_check::{GuardSettings, Monitor},
        parse_meta,
        pii::MaskingAi,
    },
    chat::dimension_dialogue::{ReplyFilter, scrub_visible},
    radar::{scoring::parse_scores, store::Rubric},
    summary::main_argument_tree::{Transcript, parse_and_build, render_html},
    voice::sentence::SentenceSplitter,
};

fuzz_target!(|text: &str| -> Corpus {
    let Some((header, body)) = text.split_once('\n') else {
        return Corpus::Reject;
    };
    let Some((name, cuts)) = header.split_once(' ') else {
        return Corpus::Reject;
    };
    let Ok(cuts) = cuts.parse::<u64>() else {
        return Corpus::Reject;
    };
    let chunks = split(body, cuts);
    match name {
        "json-reply" => json_reply(body, &chunks),
        "delimited-reply" => same_when_split(body, &chunks, false),
        "filter" => filter(body, &chunks),
        "sentence" => sentence(body, &chunks),
        "language" => language(body, &chunks),
        "scores" => scores(body),
        "tree" => tree(body),
        "pii" => pii(body, cuts),
        _ => return Corpus::Reject,
    }
    Corpus::Keep
});

/// 以 `cuts` 為種子切成 1 到 8 個字元的小段；0 代表不切。
fn split(text: &str, mut cuts: u64) -> Vec<&str> {
    if cuts == 0 {
        return vec![text];
    }
    let mut out = Vec::new();
    let mut rest = text;
    while !rest.is_empty() {
        cuts = cuts.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
        let size = 1 + (cuts >> 61) as usize;
        let at = rest.char_indices().nth(size).map_or(rest.len(), |(i, _)| i);
        let (head, tail) = rest.split_at(at);
        out.push(head);
        rest = tail;
    }
    out
}

fn visible_and_meta(chunks: &[&str], structured: bool) -> (String, String) {
    let mut splitter = ReplySplitter::new(structured);
    let mut visible: String = chunks.iter().map(|c| splitter.push(c)).collect();
    let (rest, meta) = splitter.finish();
    visible.push_str(&rest);
    (visible, meta)
}

fn same_when_split(body: &str, chunks: &[&str], structured: bool) {
    let whole = visible_and_meta(&[body], structured);
    assert_eq!(visible_and_meta(chunks, structured), whole);
    parse_meta(&whole.1);
}

/// 照格式輸出時，畫面上的文字要等於 JSON 裡 `reply` 的值。
fn json_reply(body: &str, chunks: &[&str]) {
    same_when_split(body, chunks, true);
    // 欄位重複時兩邊取的不是同一個，不比
    if body.matches("reply").count() == 1
        && let Ok(Value::Object(fields)) = serde_json::from_str(body)
        && let Some(Value::String(reply)) = fields.get("reply")
    {
        assert_eq!(&visible_and_meta(chunks, true).0, reply);
    }
}

fn filter(body: &str, chunks: &[&str]) {
    // 太長的括號不等它閉合就放行（`MAX_HELD_SPAN`），是已知的取捨，不比
    let too_long = |(i, _)| {
        body[i..]
            .chars()
            .position(|c| matches!(c, '）' | ')'))
            .is_some_and(|n| n >= 80)
    };
    if body.match_indices(['（', '(']).any(too_long) {
        return;
    }
    let mut filter = ReplyFilter::default();
    let mut streamed: String = chunks.iter().map(|c| filter.push(c)).collect();
    streamed.push_str(&filter.finish());
    assert_eq!(streamed, scrub_visible(body));
}

/// 斷句只能切開文字，不能掉字；念到哪裡的位置只會往前，也不會超過全文。
fn sentence(body: &str, chunks: &[&str]) {
    let visible = |s: &str| s.chars().filter(|c| !c.is_whitespace()).collect::<String>();
    for language in ["zh-TW", "en", "es"] {
        let mut splitter = SentenceSplitter::new(language);
        let mut out: Vec<_> = chunks.iter().flat_map(|c| splitter.push(c)).collect();
        out.extend(splitter.finish());
        let spoken: String = out.iter().map(|s| visible(&s.text)).collect();
        assert_eq!(spoken, visible(body), "{language}");
        let ends: Vec<_> = out.iter().map(|s| s.text_end_chars).collect();
        assert!(ends.is_sorted(), "{language}: {ends:?}");
        assert!(ends.last().is_none_or(|end| *end <= body.chars().count()));
    }
}

/// 沒有被攔下時，語言檢查不能改動內容。
fn language(body: &str, chunks: &[&str]) {
    for target in ["zh-TW", "en", "es"] {
        let mut monitor = Monitor::new(target, GuardSettings::default());
        let mut passed = String::new();
        let mut rejected = false;
        for chunk in chunks {
            let out = monitor.push(chunk);
            passed.push_str(&out.passed);
            rejected |= out.rejected.is_some();
        }
        let out = monitor.finish();
        passed.push_str(&out.passed);
        if !rejected && out.rejected.is_none() {
            assert_eq!(passed, body, "{target}");
        }
    }
}

fn scores(body: &str) {
    let ids = || (1..=6).map(|i| format!("d{i}")).collect();
    for rubric in [Rubric::new(ids(), 5), Rubric::stance(ids())] {
        if let Ok(scores) = parse_scores(body, &rubric) {
            assert!(rubric.validate(&scores).is_ok());
        }
    }
}

static TRANSCRIPT: LazyLock<Transcript> = LazyLock::new(|| {
    serde_json::from_value(serde_json::json!({
        "topic_id": "TREE",
        "motion": "工具使用",
        "rounds": [
            {"ai_question": "你怎麼看？", "user_answer": "我支持工具。可以省時。<img src=x>"},
            {"ai_question": "為什麼？", "user_answer": "後來我改成不要使用工具。"},
        ],
    }))
    .unwrap()
});

/// 模型寫的標題與論點會放進 HTML，標籤一定要跳脫。
fn tree(body: &str) {
    if let Ok((_, tree)) = parse_and_build(&TRANSCRIPT, body) {
        let html = render_html(&tree);
        for tag in ["<script", "<img", "<svg", "<iframe"] {
            assert!(!html.contains(tag), "unescaped {tag}");
        }
    }
}

#[derive(Default)]
struct Recorder(Mutex<Option<AiRequest>>);

#[async_trait]
impl AiProvider for Recorder {
    async fn stream_chat(&self, req: AiRequest) -> Result<AiStream, AiError> {
        *self.0.lock().unwrap() = Some(req);
        Ok(Box::pin(futures_util::stream::empty()))
    }
}

/// 不論前後文是什麼，以空白隔開的個資都不能送到 AI 供應商。
fn pii(body: &str, at: u64) {
    static RUNTIME: LazyLock<tokio::runtime::Runtime> = LazyLock::new(|| {
        tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap()
    });
    const SECRETS: [&str; 4] = [
        "student@example.com",
        "A123456789",
        "12345678A",
        "0912345678",
    ];
    let at = at as usize % (body.chars().count() + 1);
    let at = body.char_indices().nth(at).map_or(body.len(), |(i, _)| i);
    let (before, after) = body.split_at(at);
    let recorder = Arc::new(Recorder::default());
    let masking = MaskingAi::new(recorder.clone());
    for (i, secret) in SECRETS.iter().enumerate() {
        if body.contains(secret) {
            continue;
        }
        let text = format!("{before} {secret} {after}");
        let req = AiRequest {
            system: text.clone(),
            messages: vec![ChatTurn {
                role: ChatRole::User,
                content: text,
            }],
        };
        assert!(RUNTIME.block_on(masking.stream_chat(req)).is_ok());
        let sent = recorder.0.lock().unwrap().take().unwrap();
        for text in [&sent.system, &sent.messages[0].content] {
            assert!(!text.contains(secret), "SECRETS[{i}] was sent");
        }
    }
}
