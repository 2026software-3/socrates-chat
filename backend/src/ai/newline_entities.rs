//! 模型偶爾把換行寫成 HTML 代碼（`&#10;`、`&#x0A;`），學生會看到代碼本身（#1357）。
//! 只轉換行，其他代碼（`&lt;`、`&amp;`、超出範圍的數字）原樣保留，所以不會產生標籤，也不會改到內容。

/// 代碼最長的長度（含 `&` 與 `;`），容許前面補幾個零；超過就不再等它寫完，直接放行。
const MAX_HELD: usize = 12;

enum Held {
    LineFeed,
    CarriageReturn,
    /// 後面再接幾個字元可能是換行代碼
    Unfinished,
    Other,
}

fn classify(held: &str) -> Held {
    let Some(body) = held.strip_prefix("&#") else {
        return if held == "&" {
            Held::Unfinished
        } else {
            Held::Other
        };
    };
    let (body, [line_feed, carriage_return]) = match body.strip_prefix(['x', 'X']) {
        Some(hex) => (hex, ["a", "d"]),
        None => (body, ["10", "13"]),
    };
    let number = body.trim_end_matches(';').trim_start_matches('0');
    if body.ends_with(';') {
        return if number.eq_ignore_ascii_case(line_feed) {
            Held::LineFeed
        } else if number.eq_ignore_ascii_case(carriage_return) {
            Held::CarriageReturn
        } else {
            Held::Other
        };
    }
    let may_become = |code: &str| {
        code.get(..number.len())
            .is_some_and(|start| start.eq_ignore_ascii_case(number))
    };
    if held.len() < MAX_HELD && (may_become(line_feed) || may_become(carriage_return)) {
        Held::Unfinished
    } else {
        Held::Other
    }
}

/// 把換行的 HTML 代碼轉成 `\n`（`&#13;&#10;` 算一個換行）。代碼可能切在兩段串流之間，
/// 所以先留著結尾還沒寫完的部分；不管怎麼切，各段輸出合起來都相同。
#[derive(Default)]
pub struct NewlineEntities {
    held: String,
    after_carriage_return: bool,
}

impl NewlineEntities {
    pub fn push(&mut self, chunk: &str) -> String {
        if self.held.is_empty() && !self.after_carriage_return && !chunk.contains('&') {
            return chunk.to_owned();
        }
        let mut out = String::with_capacity(self.held.len() + chunk.len());
        for c in chunk.chars() {
            // `&` 一定是新代碼的開頭，前面留著的就不會是換行代碼
            if c == '&' {
                self.release(&mut out);
            } else if self.held.is_empty() {
                self.after_carriage_return = false;
                out.push(c);
                continue;
            }
            self.held.push(c);
            match classify(&self.held) {
                Held::Unfinished => {}
                Held::Other => self.release(&mut out),
                Held::LineFeed => {
                    self.held.clear();
                    if !std::mem::take(&mut self.after_carriage_return) {
                        out.push('\n');
                    }
                }
                Held::CarriageReturn => {
                    self.held.clear();
                    self.after_carriage_return = true;
                    out.push('\n');
                }
            }
        }
        out
    }

    /// 串流結束：沒寫完的部分不是代碼，原樣送出。
    pub fn finish(self) -> String {
        self.held
    }

    fn release(&mut self, out: &mut String) {
        if !self.held.is_empty() {
            self.after_carriage_return = false;
            out.push_str(&self.held);
            self.held.clear();
        }
    }
}

/// 整段文字的 [`NewlineEntities`]。
pub fn decode(text: &str) -> String {
    let mut entities = NewlineEntities::default();
    let mut out = entities.push(text);
    out.push_str(&entities.finish());
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const CASES: [(&str, &str); 18] = [
        ("甲&#10;&#10;乙", "甲\n\n乙"),
        ("a&#x0A;b&#xA;c&#Xa;d", "a\nb\nc\nd"),
        ("a&#010;b&#x000a;c", "a\nb\nc"),
        ("a&#13;b&#xD;c&#x0d;d", "a\nb\nc\nd"),
        ("a&#13;&#10;b", "a\nb"),
        ("a&#13;&#10;&#13;&#10;b", "a\n\nb"),
        ("a&#13;x&#10;b", "a\nx\nb"),
        ("&&#10;&#&#10;", "&\n&#\n"),
        ("&lt;b&gt; &amp; &quot;", "&lt;b&gt; &amp; &quot;"),
        ("&amp;#10;", "&amp;#10;"),
        ("&#60;img&#62; &#x3C;", "&#60;img&#62; &#x3C;"),
        ("&#9999999; &#x110000;", "&#9999999; &#x110000;"),
        ("&#1; &#100; &#130; &#xAB;", "&#1; &#100; &#130; &#xAB;"),
        ("&#; &#x; &#0;", "&#; &#x; &#0;"),
        ("&#00000000000000010;", "&#00000000000000010;"),
        ("R&D 和 #10;", "R&D 和 #10;"),
        ("甲&#1", "甲&#1"),
        ("甲&#1甲乙", "甲&#1甲乙"),
    ];

    #[test]
    fn only_newline_entities_are_decoded() {
        for (input, expected) in CASES {
            assert_eq!(decode(input), expected, "{input}");
        }
    }

    #[test]
    fn every_split_gives_the_same_text() {
        for (input, expected) in CASES {
            let cuts: Vec<usize> = input
                .char_indices()
                .map(|(i, _)| i)
                .chain([input.len()])
                .collect();
            for &a in &cuts {
                for &b in cuts.iter().filter(|&&b| b >= a) {
                    let mut entities = NewlineEntities::default();
                    let mut out = String::new();
                    for part in [&input[..a], &input[a..b], &input[b..]] {
                        out.push_str(&entities.push(part));
                    }
                    out.push_str(&entities.finish());
                    assert_eq!(out, expected, "{input} at {a}, {b}");
                }
            }
        }
    }

    #[test]
    fn ordinary_text_is_not_held_back() {
        let mut entities = NewlineEntities::default();
        assert_eq!(entities.push("你覺得"), "你覺得");
        assert_eq!(entities.push("R&D"), "R&D");
        assert_eq!(entities.push("好。&#1"), "好。");
        assert_eq!(entities.push("0;嗎"), "\n嗎");
        assert_eq!(entities.finish(), "");
    }
}
