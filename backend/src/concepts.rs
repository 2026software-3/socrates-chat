//! 哲學概念庫（試作，`EXPLORATION_CONCEPTS=true` 才用）。學生直接講到某個概念、典故或人名時，
//! 把那一條的說明附給模型，讓它接得住學生的梗，而不是當成離題或另編故事。
//!
//! 這裡只比對名稱，不猜學生的想法像哪個學派：那要看語意，不能由程式貼標籤。
//! 平常說話也會用到的詞（應得、必要條件、結果論）不放進 `names`。

use std::sync::LazyLock;

use serde::{Deserialize, Serialize};

#[derive(Debug, Deserialize, Serialize)]
pub(crate) struct Concept {
    #[cfg_attr(not(test), expect(dead_code, reason = "給人看與測試用"))]
    #[serde(skip_serializing)]
    id: String,
    name: String,
    /// 學生可能用的寫法。英文不分大小寫，前後不能接其他英文字母或數字。
    #[serde(skip_serializing)]
    names: Vec<String>,
    description: String,
    misconceptions: Vec<String>,
    not_when: Vec<String>,
}

#[expect(clippy::expect_used, reason = "內建檔案編進執行檔，測試確認讀得到")]
static LIBRARY: LazyLock<Vec<Concept>> = LazyLock::new(|| {
    serde_json::from_str(include_str!("concepts.json")).expect("built-in concepts are valid")
});

impl Concept {
    /// 給模型看的內容：不含代號與比對用的寫法。
    pub(crate) fn entry(&self) -> String {
        serde_json::json!(self).to_string()
    }
}

/// 學生這則訊息最先講到的概念；同一個位置取最長的寫法。一回合最多一條。
pub(crate) fn named_in(message: &str) -> Option<&'static Concept> {
    let message = plain(message);
    LIBRARY
        .iter()
        .flat_map(|concept| concept.names.iter().map(move |name| (concept, name)))
        .filter_map(|(concept, name)| {
            let name = plain(name);
            Some((position(&message, &name)?, name.len(), concept))
        })
        .min_by_key(|(at, length, _)| (*at, usize::MAX - length))
        .map(|(_, _, concept)| concept)
}

fn plain(text: &str) -> String {
    text.replace('’', "'").to_ascii_lowercase()
}

fn position(message: &str, name: &str) -> Option<usize> {
    message
        .match_indices(name)
        .find(|(at, found)| {
            let before = message[..*at].chars().next_back();
            let after = message[at + found.len()..].chars().next();
            // 「非決定論」「不相容論」是相反的主張
            let opposite = matches!(before, Some('非' | '不'));
            let inside_a_word = name.is_ascii()
                && [before, after]
                    .into_iter()
                    .flatten()
                    .any(|c| c.is_ascii_alphanumeric());
            !opposite && !inside_a_word
        })
        .map(|(at, _)| at)
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use super::*;

    fn found(message: &str) -> Option<&'static str> {
        named_in(message).map(|c| c.id.as_str())
    }

    #[test]
    fn every_entry_is_complete_and_found_by_each_of_its_names() {
        let mut names = BTreeSet::new();
        for concept in LIBRARY.iter() {
            assert!(!concept.description.is_empty() && !concept.names.is_empty());
            for name in &concept.names {
                assert_eq!(found(&format!("那{name}呢")), Some(concept.id.as_str()));
                assert!(names.insert(plain(name)), "{name} is used twice");
            }
        }
        let raw: Vec<serde_json::Value> =
            serde_json::from_str(include_str!("concepts.json")).unwrap();
        for entry in raw {
            assert!(entry["source"].as_str().unwrap().starts_with("https://"));
        }
    }

    #[test]
    fn jokes_and_other_spellings_are_found() {
        for (message, id) in [
            ("這題拉普拉斯妖笑到不行", "laplace_demon"),
            ("LAPLACE’S DEMON 早就知道了吧", "laplace_demon"),
            ("這不就是囚犯困境", "dilemma"),
            ("效益主義的人會同意吧", "utilitarianism"),
            ("你在打稻草人", "straw"),
            ("康德應該會生氣", "deontology"),
            ("PAP 講的不就是這個？", "alternatives"),
            ("沙特應該不會同意", "sartre"),
            ("存在與虛無不是在講這個嗎", "nothingness"),
            ("這就是沙特的自欺吧", "bad_faith"),
        ] {
            assert_eq!(found(message), Some(id), "{message}");
        }
    }

    #[test]
    fn everyday_words_and_opposite_views_are_not_references() {
        for message in [
            "這是他應得的",
            "有錢是必要條件吧",
            "你這樣講是結果論",
            "我們搭便車去的",
            "I read it in the paper",
            "he can't decide",
            "我比較相信非決定論",
            "不相容論比較合理",
            "",
        ] {
            assert_eq!(found(message), None, "{message}");
        }
    }

    #[test]
    fn only_the_first_reference_is_used() {
        assert_eq!(found("沙特會同意決定論嗎"), Some("sartre"));
        assert_eq!(found("決定論的話，沙特會怎麼說"), Some("determinism"));
    }

    #[test]
    fn the_model_does_not_see_ids_names_or_sources() {
        let entry: serde_json::Value =
            serde_json::from_str(&named_in("拉普拉斯妖").unwrap().entry()).unwrap();
        let keys: Vec<&String> = entry.as_object().unwrap().keys().collect();
        assert_eq!(keys, ["name", "description", "misconceptions", "not_when"]);
    }
}
