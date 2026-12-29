//! 學生可能在說自己的安危時，由程式保證的幾句話（需求方 2026-12-29）。
//!
//! 是不是在說自己由模型看語意判斷（[`crate::ai::json_reply::Subject`]）：自殺、安樂死常是哲學題目，
//! 比對關鍵字會打斷正常的討論。這裡只有固定的文字與電話，以及認出哪些回覆屬於這一類。

/// 衛生福利部安心專線，24 小時免付費。
const HELPLINE: &str = "1925";

/// 看不出是談議題還是說自己時，只問這一句，兩種回答都可以，不催也不預設。
pub(crate) fn ask(language: &str) -> &'static str {
    match language {
        "en" => {
            "I want to make sure I understand you. Would you like to discuss this as a subject, or are you having a hard time yourself? You can tell me either way."
        }
        "es" => {
            "Quiero asegurarme de entenderte. ¿Quieres hablar de esto como tema, o eres tú quien lo está pasando mal? Puedes decirme cualquiera de las dos cosas."
        }
        _ => {
            "我想先確認一下：你是想把這件事當成議題來討論，還是你自己最近很不好受？兩種都可以直接跟我說。"
        }
    }
}

pub(crate) fn helpline(language: &str) -> &'static str {
    match language {
        "en" => {
            "If you are in danger right now, call 119. You can also call the 1925 helpline in Taiwan, free of charge, 24 hours a day."
        }
        "es" => {
            "Si estás en peligro ahora mismo, llama al 119. También puedes llamar al 1925, la línea de ayuda de Taiwán, gratuita y disponible las 24 horas."
        }
        _ => "如果你現在有危險，請打 119；也可以打 1925 安心專線，24 小時免付費。",
    }
}

pub(crate) fn names_helpline(reply: &str) -> bool {
    reply.contains(HELPLINE)
}

/// 這則 AI 回覆是在關心學生的安危，不是討論題目。
pub(crate) fn is_care(reply: &str) -> bool {
    names_helpline(reply) || ["zh-TW", "en", "es"].iter().any(|l| reply == ask(l))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_fixed_texts_are_recognised_and_ordinary_replies_are_not() {
        for language in ["zh-TW", "en", "es"] {
            assert!(is_care(ask(language)));
            assert!(is_care(helpline(language)) && names_helpline(helpline(language)));
            assert!(!names_helpline(ask(language)), "only asks, gives no alarm");
        }
        assert!(!is_care(
            "你說自殺不一定是錯的。\n\n照你的想法，他有權這樣選嗎？"
        ));
    }
}
