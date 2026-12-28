//! 使用者輸入文字的共用檢查；各欄位的上限見 `docs/specs/decisions.md` 的 S-22。

/// 匯入姓名、顯示名稱與 Google 帳號名稱。
pub const MAX_PERSON_NAME_CHARS: usize = 50;
/// 題目標題、活動標題與教室名稱。
pub const MAX_TITLE_CHARS: usize = 100;
/// 教室說明與活動說明。
pub const MAX_DESCRIPTION_CHARS: usize = 2_000;
/// 譯文的上限是原文上限的幾倍（英文、西文通常比中文長）。
pub const TRANSLATION_FACTOR: usize = 2;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Lines {
    /// 名稱、標題：不接受換行、其他控制字元與改變文字方向的字元。
    Single,
    /// 說明、內文：可以換行，只擋存不進資料庫的 NUL。
    Multi,
}

/// 改變前後文字方向的控制字元：會讓整行顯示順序顛倒，也能用來偽裝名稱。
fn is_bidi_control(c: char) -> bool {
    matches!(c, '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}')
}

fn is_visible(c: char) -> bool {
    !(c.is_whitespace()
        || c.is_control()
        || matches!(c,
            '\u{00AD}' | '\u{034F}' | '\u{061C}' | '\u{115F}' | '\u{1160}' | '\u{17B4}' | '\u{17B5}'
            | '\u{180B}'..='\u{180F}' | '\u{200B}'..='\u{200F}' | '\u{202A}'..='\u{202E}'
            | '\u{2060}'..='\u{206F}' | '\u{2800}' | '\u{3164}' | '\u{FE00}'..='\u{FE0F}'
            | '\u{FEFF}' | '\u{FFA0}' | '\u{E0000}'..='\u{E0FFF}'))
}

/// 單行文字裡不該出現的字元。U+2028／U+2029 不屬於 `is_control`，但同樣會換行。
fn breaks_line(c: char) -> bool {
    c.is_control() || is_bidi_control(c) || matches!(c, '\u{2028}' | '\u{2029}')
}

/// 去頭尾空白後的內容；沒有任何看得見的字、超過 `max` 個 Unicode 字元，或含不允許的字元時回 `None`。
/// 零寬連接字元等仍可以和看得見的字一起出現（表情組合與部分文字需要）。
pub fn clean(raw: &str, max: usize, lines: Lines) -> Option<String> {
    let text = raw.trim();
    let forbidden = |c: char| match lines {
        Lines::Single => breaks_line(c),
        Lines::Multi => c == '\0',
    };
    (text.chars().count() <= max && text.chars().any(is_visible) && !text.chars().any(forbidden))
        .then(|| text.to_owned())
}

/// 外部帶入、不能要求使用者修正的名稱（Google 帳號）：換行改成空白、去掉不允許的字元並截到上限；
/// 沒剩下看得見的字回 `None`。
pub fn truncate_name(raw: &str) -> Option<String> {
    let kept: String = raw
        .chars()
        .map(|c| if c.is_whitespace() { ' ' } else { c })
        .filter(|c| !breaks_line(*c))
        .collect::<String>()
        .trim()
        .chars()
        .take(MAX_PERSON_NAME_CHARS)
        .collect();
    clean(&kept, MAX_PERSON_NAME_CHARS, Lines::Single)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counts_characters_after_trimming() {
        let exact = "字".repeat(100);
        assert_eq!(
            clean(&format!("  {exact}\n"), 100, Lines::Single),
            Some(exact.clone())
        );
        assert_eq!(clean(&format!("{exact}字"), 100, Lines::Single), None);
    }

    #[test]
    fn text_without_a_visible_character_is_rejected() {
        for blank in ["", "  \n", "\u{200B}", "\u{FEFF}\u{2060}", "\u{3164}"] {
            assert_eq!(clean(blank, 100, Lines::Single), None, "{blank:?}");
            assert_eq!(clean(blank, 100, Lines::Multi), None, "{blank:?}");
        }
    }

    #[test]
    fn line_breaks_are_only_allowed_in_multi_line_text() {
        for text in ["一\n二", "一\t二", "一\u{2028}二", "一\u{202E}二"] {
            assert_eq!(clean(text, 100, Lines::Single), None, "{text:?}");
            assert!(clean(text, 100, Lines::Multi).is_some(), "{text:?}");
        }
        assert_eq!(clean("一\0二", 100, Lines::Multi), None);
    }

    #[test]
    fn joined_emoji_and_accents_are_kept() {
        for text in ["👨‍👩‍👧‍👦", "Maximiliano Fernández de Córdoba", "❤️"] {
            assert_eq!(clean(text, 50, Lines::Single).as_deref(), Some(text));
        }
    }

    #[test]
    fn external_names_are_cut_instead_of_rejected() {
        assert_eq!(truncate_name(&"字".repeat(60)), Some("字".repeat(50)));
        assert_eq!(
            truncate_name(" Ana\u{202E}\nPérez "),
            Some("Ana Pérez".to_owned())
        );
        assert_eq!(truncate_name("\u{200B}"), None);
    }
}
