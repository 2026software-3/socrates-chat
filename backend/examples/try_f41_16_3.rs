//! #989 思考軌跡與帶走的問題：以固定合成情境呼叫正式的總結提示（說明見 eval/experiments/f41_16_3_README.md）。

use std::{env, error::Error, sync::Arc, time::Duration};

use serde::Deserialize;
use serde_json::json;
use socrates_chat_backend::{
    ai::key_pool::KeyPool,
    ai::pii::MaskingAi,
    ai::{
        AiRequest, ChatRole, ChatTurn, OpenAiProvider, Summary, build_summary_prompt,
        collect_background, format_transcript, parse_summary, rules_version,
    },
    config::load_openai_keys,
};

const CASES: &str = include_str!("../eval/cases/f41_16_3_cases.json");
const REVIEW_VERSION: &str = "f41.16.3-review-v1";

#[derive(Deserialize)]
struct Message {
    role: String,
    content: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "lowercase")]
enum Expected {
    Present,
    Null,
}

#[derive(Deserialize)]
struct Case {
    id: String,
    language: String,
    title: String,
    guiding_questions: Vec<String>,
    conversation: Vec<Message>,
    expected: Expected,
    annotation_reason: String,
}

impl Case {
    fn turns(&self) -> Vec<ChatTurn> {
        self.conversation
            .iter()
            .map(|m| ChatTurn {
                role: if m.role == "user" {
                    ChatRole::User
                } else {
                    ChatRole::Assistant
                },
                content: m.content.clone(),
            })
            .collect()
    }

    fn request(&self) -> AiRequest {
        AiRequest {
            system: build_summary_prompt(&self.title, &self.guiding_questions, &self.language),
            messages: vec![ChatTurn {
                role: ChatRole::User,
                content: format_transcript(&self.turns(), &self.language),
            }],
        }
    }

    fn structure_passed(&self, summary: &Summary) -> bool {
        [
            &summary.starting_point,
            &summary.key_question,
            &summary.take_away_question,
        ]
        .into_iter()
        .all(|field| field.is_some() == matches!(self.expected, Expected::Present))
    }
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn Error>> {
    dotenvy::dotenv().ok();
    let model = env::var("OPENAI_MODEL")?;
    let url = env::var("OPENAI_BASE_URL").unwrap_or_else(|_| "https://api.openai.com/v1".into());
    let keys = load_openai_keys().map_err(|_| "OpenAI credentials are unavailable")?;
    let keys = Arc::new(KeyPool::new(keys).ok_or("OpenAI credentials are unavailable")?);
    let provider = MaskingAi::new(Arc::new(OpenAiProvider::new(&url, keys, &model)));
    let cases: Vec<Case> = serde_json::from_str(CASES)?;
    for case in cases {
        let raw = collect_background(&provider, case.request(), Duration::from_secs(90))
            .await
            .ok();
        let parsed = raw.as_deref().and_then(parse_summary);
        let summary = parsed.clone().map(|s| s.check_questions(&case.turns()));
        println!(
            "{}",
            json!({
                "case": case.id, "language": case.language, "model": model,
                "rules_version": rules_version(&case.language), "review_version": REVIEW_VERSION,
                "structure_passed": summary.as_ref().is_some_and(|s| case.structure_passed(s)),
                "key_question_rejected": parsed.is_some_and(|s| s.key_question.is_some())
                    && summary.as_ref().is_some_and(|s| s.key_question.is_none()),
                "stance": summary.as_ref().map(|s| &s.stance),
                "reasons": summary.as_ref().map(|s| &s.reasons),
                "claim": summary.as_ref().and_then(|s| s.claim.as_ref()),
                "starting_point": summary.as_ref().and_then(|s| s.starting_point.as_ref()),
                "key_question": summary.as_ref().and_then(|s| s.key_question.as_ref()),
                "take_away_question": summary.as_ref().and_then(|s| s.take_away_question.as_ref()),
                "annotation_reason": case.annotation_reason, "qualitative_review": "pending",
            })
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cases_cover_every_language_and_both_expectations_with_the_product_prompt() {
        let cases: Vec<Case> = serde_json::from_str(CASES).unwrap();
        for language in ["zh-TW", "en", "es"] {
            assert!(
                cases
                    .iter()
                    .any(|c| c.language == language && matches!(c.expected, Expected::Present)),
                "{language}"
            );
            assert!(rules_version(language).ends_with(language));
        }
        assert!(cases.iter().any(|c| matches!(c.expected, Expected::Null)));
        for (i, case) in cases.iter().enumerate() {
            assert!(
                cases[..i].iter().all(|c| c.id != case.id),
                "{} 重複",
                case.id
            );
            assert!(!case.annotation_reason.trim().is_empty(), "{}", case.id);
            assert!(
                case.conversation
                    .iter()
                    .all(|m| ["user", "assistant"].contains(&m.role.as_str())),
                "{}",
                case.id
            );
            let request = case.request();
            assert!(request.system.contains("key_question"), "{}", case.id);
            assert!(
                request.messages[0]
                    .content
                    .contains(&case.conversation[0].content)
            );
        }
    }

    #[test]
    fn a_made_up_question_does_not_pass_a_case_that_expects_a_trajectory() {
        let cases: Vec<Case> = serde_json::from_str(CASES).unwrap();
        let case = &cases[0];
        let summary = |question: &str| {
            let raw = json!({
                "stance": "立場", "reasons": "理由", "starting_point": "起點",
                "key_question": question, "take_away_question": "接下來呢？",
            });
            parse_summary(&raw.to_string())
                .unwrap()
                .check_questions(&case.turns())
        };
        assert!(case.structure_passed(&summary("如果那一個人是你的家人，你還會拉桿嗎？")));
        assert!(!case.structure_passed(&summary("如果是一百個人呢？")));
    }
}
