//! 規則有變動時遞增 `ai::RULES_VERSION`。

use std::sync::{Arc, LazyLock};

use async_trait::async_trait;
use regex::Regex;

use crate::ai::{
    AiError, AiProvider, AiRequest, AiStream, ReplySchema, StructuredCompletion, StructuredRequest,
};

/// 台灣市話區碼（去掉開頭的 0）；較長的放前面，讓 `037` 不會先被當成 `03`。
const AREA: &str = "(?:826|836|37|49|82|89|[2-8])";

const LOCAL: &str = "(?:[0-9]{2,4}[ -][0-9]{4}|[0-9]{6,8})";

const MOBILE: &str = "(?:\\+?886[ -]?|0)9(?:[ -]?[0-9]){8}";

static EMAIL: LazyLock<Regex> =
    LazyLock::new(|| compile("[A-Za-z0-9._%+-]+@[A-Za-z0-9-]+(?:\\.[A-Za-z0-9-]+)+"));

static IDS_AND_PHONES: LazyLock<[(Regex, &str); 3]> = LazyLock::new(|| {
    let landline = format!("(?:\\+?886[ -]?\\(?{AREA}\\)?|\\(?0{AREA}\\)?)[ -]?{LOCAL}");
    [
        (compile("[A-Za-z][12][0-9]{8}"), "[NATIONAL_ID]"),
        (compile("[0-9]{8}[A-Za-z]"), "[STUDENT_ID]"),
        (compile(&format!("{MOBILE}|{landline}")), "[PHONE]"),
    ]
});

fn compile(pattern: &str) -> Regex {
    Regex::new(pattern).expect("pii masking rules must compile")
}

/// 所有規則中最少需要的 ASCII 數字數（學號 8 碼、身分證 9 碼、市話／手機 ≥ 8 碼）。
const MIN_ID_OR_PHONE_DIGITS: usize = 8;

/// 單趟掃描快速檢查是否可能含有 email 或 8 碼以上證號／電話，無關文字直接跳過 4 個正則引擎。
#[inline]
fn scan_pii_hints(bytes: &[u8]) -> (bool, bool) {
    let mut has_at = false;
    let mut digits = 0usize;
    for &b in bytes {
        if b == b'@' {
            has_at = true;
            if digits >= MIN_ID_OR_PHONE_DIGITS {
                return (true, true);
            }
        } else if b.is_ascii_digit() {
            digits += 1;
            if has_at && digits >= MIN_ID_OR_PHONE_DIGITS {
                return (true, true);
            }
        }
    }
    (has_at, digits >= MIN_ID_OR_PHONE_DIGITS)
}

pub(crate) fn mask(text: String) -> String {
    let (has_at, has_digits) = scan_pii_hints(text.as_bytes());
    if !has_at && !has_digits {
        return text;
    }
    let after_email = if has_at {
        mask_with(text, &EMAIL, "[EMAIL]")
    } else {
        text
    };
    if !has_digits {
        return after_email;
    }
    IDS_AND_PHONES
        .iter()
        .fold(after_email, |text, (re, placeholder)| {
            mask_with(text, re, placeholder)
        })
}

fn mask_with(text: String, re: &Regex, placeholder: &str) -> String {
    replace_isolated(&text, re, placeholder).unwrap_or(text)
}

fn replace_isolated(text: &str, re: &Regex, placeholder: &str) -> Option<String> {
    let isolated = |c: Option<char>| !c.is_some_and(|c| c.is_ascii_alphanumeric());
    let mut out = String::new();
    let (mut copied, mut from) = (0, 0);
    while let Some(m) = re.find_at(text, from) {
        if isolated(text[..m.start()].chars().next_back())
            && isolated(text[m.end()..].chars().next())
        {
            if copied == 0 {
                out.reserve(text.len());
            }
            out.push_str(&text[copied..m.start()]);
            out.push_str(placeholder);
            (copied, from) = (m.end(), m.end());
        } else {
            from = m.start() + text[m.start()..].chars().next().map_or(1, char::len_utf8);
        }
    }
    if copied == 0 {
        return None;
    }
    out.push_str(&text[copied..]);
    Some(out)
}

fn mask_request(req: &mut AiRequest) {
    req.system = mask(std::mem::take(&mut req.system));
    for turn in &mut req.messages {
        turn.content = mask(std::mem::take(&mut turn.content));
    }
}

/// 在送出前遮蔽請求中所有文字（系統提示與每則訊息）的 `AiProvider`。
pub struct MaskingAi {
    inner: Arc<dyn AiProvider>,
}

impl MaskingAi {
    pub fn new(inner: Arc<dyn AiProvider>) -> Self {
        LazyLock::force(&EMAIL);
        LazyLock::force(&IDS_AND_PHONES);
        Self { inner }
    }
}

#[async_trait]
impl AiProvider for MaskingAi {
    async fn complete_json(
        &self,
        mut req: StructuredRequest,
    ) -> Result<StructuredCompletion, AiError> {
        fn mask_value(value: &mut serde_json::Value) {
            match value {
                serde_json::Value::String(text) => *text = mask(std::mem::take(text)),
                serde_json::Value::Array(items) => items.iter_mut().for_each(mask_value),
                serde_json::Value::Object(fields) => fields.values_mut().for_each(mask_value),
                _ => {}
            }
        }
        req.system = mask(req.system);
        mask_value(&mut req.input);
        self.inner.complete_json(req).await
    }

    async fn stream_chat(&self, mut req: AiRequest) -> Result<AiStream, AiError> {
        mask_request(&mut req);
        self.inner.stream_chat(req).await
    }

    fn supports_structured_chat(&self) -> bool {
        self.inner.supports_structured_chat()
    }

    async fn stream_chat_structured(
        &self,
        mut req: AiRequest,
        schema: ReplySchema,
    ) -> Result<AiStream, AiError> {
        mask_request(&mut req);
        self.inner.stream_chat_structured(req, schema).await
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use super::*;
    use crate::ai::{ChatRole, ChatTurn};

    fn masked(text: &str) -> String {
        mask(text.to_string())
    }

    #[test]
    fn text_without_personal_data_is_not_copied() {
        for text in ["為什麼你認為拉桿是對的？", "代號 XA123456789Z"] {
            let original = text.to_string();
            let ptr = original.as_ptr();
            let out = mask(original);
            assert_eq!(out, text);
            assert_eq!(out.as_ptr(), ptr, "{text} was copied");
        }
        assert_eq!(masked("信箱 a@b.com"), "信箱 [EMAIL]");
    }

    #[test]
    fn masks_emails() {
        for email in [
            "student@example.com",
            "first.last+tag@mail.example.edu.tw",
            "A_B-c@sub-domain.example.org",
        ] {
            assert_eq!(
                masked(&format!("我的信箱是 {email}。")),
                "我的信箱是 [EMAIL]。"
            );
        }
    }

    #[test]
    fn masks_the_whole_email_when_the_account_looks_like_another_kind_of_id() {
        for email in [
            "wang.41347064s@school.edu.tw",
            "41347064S@school.edu.tw",
            "0912345678@example.com",
            "A123456789@gmail.com",
        ] {
            assert_eq!(masked(&format!("寄到 {email} 就好")), "寄到 [EMAIL] 就好");
        }
    }

    #[test]
    fn masks_taiwan_mobile_numbers() {
        for phone in [
            "0912345678",
            "0912-345-678",
            "0912 345 678",
            "+886912345678",
            "+886 912 345 678",
            "886912345678",
        ] {
            assert_eq!(
                masked(&format!("電話{phone}，")),
                "電話[PHONE]，",
                "{phone}"
            );
        }
    }

    #[test]
    fn masks_taiwan_landline_numbers() {
        for phone in [
            "0223456789",
            "02-23456789",
            "02-2345-6789",
            "(02)2345-6789",
            "(02) 23456789",
            "037-123456",
            "(037)123456",
            "049 2345678",
            "0826-123456",
            "08-7654321",
            "+886-2-2345-6789",
            "+886 2 23456789",
            "+886(2)23456789",
        ] {
            assert_eq!(
                masked(&format!("請打 {phone} 找我")),
                "請打 [PHONE] 找我",
                "{phone}"
            );
        }
    }

    #[test]
    fn masks_national_ids_in_either_case() {
        for id in ["A123456789", "a223456789", "Z198765432"] {
            assert_eq!(
                masked(&format!("身分證{id}")),
                "身分證[NATIONAL_ID]",
                "{id}"
            );
        }
    }

    #[test]
    fn masks_student_ids_in_either_case() {
        for id in ["11234567A", "41347064s"] {
            assert_eq!(masked(&format!("學號：{id}")), "學號：[STUDENT_ID]", "{id}");
        }
    }

    #[test]
    fn masks_several_kinds_in_one_message() {
        assert_eq!(
            masked("我是 41347064S，信箱 s@example.com，手機 0912-345-678，身分證 A123456789。"),
            "我是 [STUDENT_ID]，信箱 [EMAIL]，手機 [PHONE]，身分證 [NATIONAL_ID]。"
        );
    }

    #[test]
    fn does_not_mask_when_touching_other_letters_or_digits() {
        for text in [
            "X0912345678",
            "09123456789",
            "0912345678a",
            "BA123456789",
            "A1234567890",
            "911234567A",
            "11234567AB",
            "021234567890123",
        ] {
            assert_eq!(masked(text), text, "{text}");
        }
    }

    #[test]
    fn leaves_names_years_amounts_dates_and_long_numbers_alone() {
        for text in [
            "康德和彌爾對這題的看法不同，王小明也同意。",
            "2024 年的調查",
            "西元前 399 年蘇格拉底受審",
            "獎學金 NT$120,000 元",
            "要花 30000 元",
            "2024-05-06 上課",
            "2024/05/06",
            "5月6日 14:30",
            "編號 123456789012345",
            "電車上有 5 個人和 1 個人",
            "[EMAIL] 和 [PHONE] 已經遮蔽過",
        ] {
            assert_eq!(masked(text), text, "{text}");
        }
    }

    #[test]
    fn our_own_prompts_are_left_unchanged() {
        use crate::ai::{
            PromptContext, build_group_assign_prompt, build_regroup_prompt, build_summary_prompt,
            build_system_prompt,
        };
        for stage in 1..=3 {
            let prompt = build_system_prompt(&PromptContext {
                title: "電車難題",
                guiding_questions: &["你會拉桿嗎？".to_string()],
                stage,
                turn: 18,
                wrap_up_turn: 16,
                language: "zh-TW",
            });
            assert_eq!(masked(&prompt), prompt);
        }
        for prompt in [
            build_summary_prompt("電車難題", &["你會拉桿嗎？".to_string()], "zh-TW"),
            build_group_assign_prompt("電車難題", &["拉桿".to_string()], "zh-TW"),
            build_regroup_prompt(
                "電車難題",
                &["該拉桿".to_string(), "不拉".to_string()],
                "zh-TW",
            ),
        ] {
            assert_eq!(masked(&prompt), prompt);
        }
    }

    #[derive(Default)]
    struct Recorder(Mutex<Vec<AiRequest>>);

    #[async_trait]
    impl AiProvider for Recorder {
        async fn stream_chat(&self, req: AiRequest) -> Result<AiStream, AiError> {
            self.0.lock().unwrap().push(req);
            Ok(Box::pin(futures_util::stream::empty()))
        }
    }

    fn request() -> AiRequest {
        AiRequest {
            system: "題目說明：聯絡 teacher@example.com".to_string(),
            messages: vec![
                ChatTurn {
                    role: ChatRole::User,
                    content: "我的手機是 0912345678".to_string(),
                },
                ChatTurn {
                    role: ChatRole::Assistant,
                    content: "為什麼？".to_string(),
                },
            ],
        }
    }

    #[tokio::test]
    async fn masking_ai_masks_the_system_prompt_and_every_message() {
        let inner = Arc::new(Recorder::default());
        let ai = MaskingAi::new(inner.clone());
        assert!(ai.stream_chat(request()).await.is_ok());

        let sent = inner.0.lock().unwrap();
        assert_eq!(sent[0].system, "題目說明：聯絡 [EMAIL]");
        assert_eq!(sent[0].messages[0].content, "我的手機是 [PHONE]");
        assert_eq!(sent[0].messages[1].content, "為什麼？");
    }
}
