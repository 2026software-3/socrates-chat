//! R3.8. Only an explicit, whole-message command gets a local response.
//! The model chooses the dialogue move on every other managed turn.
pub(crate) const UNSCORED: &str = "r35_control_unscored";
const STOP: &str = "R38_DIRECT_STOP";
const AI_STOP: &str = "R38_AI_STOP";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Decision {
    Continue, // original, unmanaged route
    Model,
    Stop,
}

impl Decision {
    pub(crate) fn reply(self, language: &str) -> Option<&'static str> {
        if self != Self::Stop { return None; }
        Some(match language {
            "en" => "Thank you for the discussion. You can press the End discussion button.",
            "es" => "Gracias por la conversación. Puedes pulsar «Terminar discusión».",
            _ => "好的，謝謝你參與討論。可以按「結束討論」按鈕。",
        })
    }
    pub(crate) fn audit(self, engagement: Option<&str>, wrap: Option<&str>,
                         wrap_up: bool, question: bool) -> Option<&'static str> {
        match self {
            Self::Continue => None,
            Self::Stop => Some(STOP),
            Self::Model => Some(match (engagement, wrap, wrap_up, question) {
                (Some("end"), _, _, false) => AI_STOP,
                (Some("end"), _, _, true) => "R38_STOP_WITH_QUESTION",
                (_, Some("confirmation"), _, true) => "R38_AI_CONFIRM",
                (_, _, true, false) => "R38_AI_OFFER",
                (_, _, _, true) => "R38_AI_QUESTION",
                _ => "R38_OTHER",
            }),
        }
    }
}

pub(crate) fn reserved(reason: &str) -> bool {
    reason.starts_with("R38_") || reason.starts_with("R37_") || reason.starts_with("R36_") || reason.starts_with("R35_")
}
pub(crate) fn unscored(reason: &str) -> bool {
    matches!(reason, STOP | AI_STOP | "R37_DIRECT_STOP" | "R37_AI_STOP" | "R36_DIRECT_STOP" | "R36_AI_STOP" | "R35_STOP_REQUEST" | "R35_REPEAT_OFFER")
}

pub(crate) fn decide<'a>(turns: impl IntoIterator<Item=(&'a str, &'a str)>) -> Decision {
    let Some(("student", text)) = turns.into_iter().last() else { return Decision::Model; };
    let command = text.trim().trim_end_matches(['。','！','!', '.']).trim().to_lowercase();
    match command.as_str() {
        "請結束這次討論" | "我要結束這次討論" | "請結束討論" |
        "please end this discussion" | "por favor, termina esta discusión" => Decision::Stop,
        _ => Decision::Model,
    }
}

pub(crate) fn instruction(language: &str, ready: bool, circling: bool) -> String {
    let button = match language {
        "en" => "End discussion",
        "es" => "Terminar discusión",
        _ => "「結束討論」",
    };
    let mut note = format!(r#"THIS TURN (R3.8)
Read the latest message in context. If the student clearly wants to leave this discussion, even indirectly, stop now. Acknowledge briefly and point once to the {button} button. No question, feedback request or final check (engagement end, question_type wrap_up, wrapup_intent closing, next_question null). Only clarify a genuinely ambiguous exit cue (engagement ambiguous, wrapup_intent confirmation). Quoting someone, discussing an ending or declining one case alone is not a stop request.
During exploration, ask one concrete question that builds on the last answer. If they want to continue, go deeper immediately. For an unexpected comparison, briefly signal what the change tests in ordinary language. Skip obvious explanations, routine recaps, menus and exit reminders.
A natural close is allowed at any score once the central reasoning and meaningful alternatives are explored and no useful question remains. Summarize briefly without a new question (question_type wrap_up, wrapup_intent closing, next_question null)."#);
    if ready { note.push_str("\nThe score is advisory. A request to continue takes priority."); }
    if circling { note.push_str("\nCheck for repetition. Keep the same issue only if the new comparison could uncover a different reason or judgment."); }
    note
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_deliberate_commands_skip_model() {
        assert_eq!(decide([("student","請結束討論！")]), Decision::Stop);
        for text in ["戰爭應該結束嗎？","「請結束討論」","我還不想結束討論",
                     "假如你說：請結束討論","我不想回答這題","我說過了",
                     "差不多要結束了吧","到此為止","我要結束了！","今天聊到這就好"] {
            assert_eq!(decide([("student",text)]), Decision::Model, "{text}");
        }
    }
    #[test]
    fn model_decisions_are_distinct() {
        let m = Decision::Model;
        assert_eq!(m.audit(Some("end"),None,false,false), Some(AI_STOP));
        assert_eq!(m.audit(Some("end"),None,true,true), Some("R38_STOP_WITH_QUESTION"));
        assert_eq!(m.audit(Some("answer"),Some("closing"),true,false), Some("R38_AI_OFFER"));
        assert_eq!(m.audit(None,Some("confirmation"),false,true), Some("R38_AI_CONFIRM"));
        assert!(!unscored("R38_AI_OFFER"));
        assert!(unscored("R35_REPEAT_OFFER"));
        assert!(unscored("R37_AI_STOP"));
        assert!(reserved("R37_AI_OFFER"));
    }
    #[test]
    fn score_does_not_force_a_question() {
        for ready in [true,false] {
            let note = instruction("zh-TW",ready,true);
            assert!(note.contains("at any score") && note.contains("結束討論"));
            assert!(!note.contains("exactly one question"));
            assert_eq!(note.matches("結束討論").count(), 1);
            assert!(note.contains("go deeper immediately"));
            assert!(note.contains("what the change tests"));
        }
    }
}
