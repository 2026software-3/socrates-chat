//! R3 對話的提示詞檔案（`src/prompts/*.txt`）。內建版本編進執行檔；測試環境設
//! `EXPLORATION_PROMPTS_DIR` 時每回合重讀那個資料夾，改文字不必重新編譯或重啟。格式見
//! `src/prompts/README.md`。
//!
//! 每回合讀一次，放在 [`Context`](crate::exploration_store::Context) 裡，回覆與評分紀錄用同一份：
//! 回覆產生到一半時改檔案，紀錄的版本也不會錯。

use std::{
    collections::BTreeMap,
    path::Path,
    sync::{Arc, LazyLock, Mutex, PoisonError},
};

use sha2::{Digest, Sha256};

const DIR_ENV: &str = "EXPLORATION_PROMPTS_DIR";
/// 遠大於現在的內容；擋掉誤放的大檔案。
const MAX_BYTES: usize = 64 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum File {
    Dialogue,
    ReplyShape,
    Recording,
    Repair,
    Turn,
    FirstAnswer,
    Concept,
}

struct Spec {
    file: File,
    name: &'static str,
    built_in: &'static str,
    /// 伺服器一定要填的內容，少了就不能用。
    fields: &'static [&'static str],
    /// 只在某種情況出現的段落。
    blocks: &'static [&'static str],
}

const SPECS: [Spec; 7] = [
    Spec {
        file: File::Dialogue,
        name: "dialogue",
        built_in: include_str!("../prompts/dialogue.txt"),
        fields: &["language", "topic"],
        blocks: &["zh"],
    },
    Spec {
        file: File::ReplyShape,
        name: "reply_shape",
        built_in: include_str!("../prompts/reply_shape.txt"),
        fields: &[],
        blocks: &["zh"],
    },
    Spec {
        file: File::Recording,
        name: "recording",
        built_in: include_str!("../prompts/recording.txt"),
        fields: &["example"],
        blocks: &["live", "background", "evidence_links"],
    },
    Spec {
        file: File::Repair,
        name: "repair",
        built_in: include_str!("../prompts/repair.txt"),
        fields: &["recording", "schema"],
        blocks: &[],
    },
    Spec {
        file: File::Turn,
        name: "turn",
        built_in: include_str!("../prompts/turn.txt"),
        fields: &["button", "open_point"],
        blocks: &["ready", "circling", "open_point", "closing", "delayed"],
    },
    Spec {
        file: File::FirstAnswer,
        name: "first_answer",
        built_in: include_str!("../prompts/first_answer.txt"),
        fields: &[],
        blocks: &[],
    },
    Spec {
        file: File::Concept,
        name: "concept",
        built_in: include_str!("../prompts/concept.txt"),
        fields: &["concept"],
        blocks: &[],
    },
];

/// 一回合用的整組提示詞。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Prompts(BTreeMap<File, Arc<str>>);

static BUILT_IN: LazyLock<Arc<Prompts>> = LazyLock::new(|| {
    Arc::new(Prompts(
        SPECS
            .iter()
            .map(|spec| (spec.file, clean(spec.built_in).into()))
            .collect(),
    ))
});

/// 資料夾裡每個檔案最近一次可用的內容。
type LastGood = Mutex<BTreeMap<File, Arc<str>>>;
static LAST_GOOD: LastGood = Mutex::new(BTreeMap::new());

impl Prompts {
    pub fn built_in() -> Arc<Self> {
        BUILT_IN.clone()
    }

    /// 這回合要用的提示詞。沒有設資料夾時不碰磁碟。
    pub(crate) fn current() -> Arc<Self> {
        match std::env::var_os(DIR_ENV) {
            Some(dir) if !dir.is_empty() => Arc::new(Self::load(Path::new(&dir), &LAST_GOOD)),
            _ => Self::built_in(),
        }
    }

    /// 不能用的檔案（存到一半、少了欄位）沿用上一次可用的內容，從沒讀成功過就用內建的。
    fn load(dir: &Path, last_good: &LastGood) -> Self {
        let mut last_good = last_good.lock().unwrap_or_else(PoisonError::into_inner);
        Self(
            SPECS
                .iter()
                .map(|spec| {
                    let path = dir.join(format!("{}.txt", spec.name));
                    let text = match read(&path, spec) {
                        Ok(text) => {
                            last_good.insert(spec.file, text.clone());
                            text
                        }
                        Err(problem) => {
                            tracing::warn!(file = spec.name, problem, "prompt file not used");
                            last_good
                                .get(&spec.file)
                                .unwrap_or_else(|| BUILT_IN.text(spec.file))
                                .clone()
                        }
                    };
                    (spec.file, text)
                })
                .collect(),
        )
    }

    fn text(&self, file: File) -> &Arc<str> {
        &self.0[&file]
    }

    /// 只留下 `shown` 裡的段落，再依序填入欄位。學生或教師寫的內容放最後，裡面的 `{{…}}` 才不會被當成欄位。
    pub(crate) fn render(&self, file: File, shown: &[&str], fields: &[(&str, &str)]) -> String {
        let mut text = select(self.text(file), |name| shown.contains(&name)).unwrap_or_default();
        for (name, value) in fields {
            text = text.replace(&format!("{{{{{name}}}}}"), value);
        }
        text.trim_end().to_owned()
    }

    pub(crate) fn is_built_in(&self) -> bool {
        *self == **BUILT_IN
    }

    /// 整組內容的雜湊，8 個十六進位字元。
    pub(crate) fn version(&self) -> String {
        let all: Vec<&str> = self.0.values().map(|text| &**text).collect();
        hash(&all.join("\0"))
    }

    /// 每個檔案內容的雜湊，記在評分紀錄，看得出改的是哪一份。
    pub(crate) fn versions(&self) -> serde_json::Value {
        SPECS
            .iter()
            .map(|spec| (spec.name.to_owned(), hash(self.text(spec.file)).into()))
            .collect::<serde_json::Map<_, _>>()
            .into()
    }
}

fn hash(text: &str) -> String {
    let digest = Sha256::digest(text.as_bytes());
    digest.iter().take(4).map(|b| format!("{b:02x}")).collect()
}

/// Windows 編輯器可能加上 BOM 或 CRLF；不讓它們改變內容和版本。
fn clean(text: &str) -> String {
    text.trim_start_matches('\u{feff}')
        .replace("\r\n", "\n")
        .trim()
        .to_owned()
}

fn read(path: &Path, spec: &Spec) -> Result<Arc<str>, &'static str> {
    let bytes = std::fs::read(path).map_err(|_| "cannot be read")?;
    if bytes.len() > MAX_BYTES {
        return Err("too large");
    }
    let text = clean(&String::from_utf8(bytes).map_err(|_| "is not UTF-8")?);
    check(&text, spec)?;
    Ok(text.into())
}

fn check(text: &str, spec: &Spec) -> Result<(), &'static str> {
    if text.is_empty() {
        return Err("is empty");
    }
    let mut unknown = false;
    let all = select(text, |name| {
        unknown |= !spec.blocks.contains(&name);
        true
    })
    .ok_or("has an unclosed [[block]]")?;
    if unknown {
        return Err("has an unknown [[block]]");
    }
    let mut rest = all;
    for field in spec.fields {
        let mark = format!("{{{{{field}}}}}");
        if !rest.contains(&mark) {
            return Err("misses a {{field}}");
        }
        rest = rest.replace(&mark, "");
    }
    if rest.contains("{{") || rest.contains("[[") {
        return Err("has an unknown {{field}} or [[block]]");
    }
    Ok(())
}

/// 處理 `[[name]]…[[/name]]`，不能巢狀。標記單獨一行時，那一行的換行也不留。標記沒有成對時是 `None`。
fn select(text: &str, mut shown: impl FnMut(&str) -> bool) -> Option<String> {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some((before, tail)) = rest.split_once("[[") {
        out.push_str(before);
        let (name, tail) = tail.split_once("]]")?;
        let (body, tail) = tail.split_once(&format!("[[/{name}]]"))?;
        if body.contains("[[") {
            return None;
        }
        // 開頭標記自成一行，結尾標記就也是。
        let own_line = (out.is_empty() || out.ends_with('\n')) && body.starts_with('\n');
        let (body, tail) = if own_line {
            (&body[1..], tail.strip_prefix('\n').unwrap_or(tail))
        } else {
            (body, tail)
        };
        if shown(name) {
            out.push_str(body);
        }
        rest = tail;
    }
    out.push_str(rest);
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Dir(std::path::PathBuf);

    impl Dir {
        /// 一份內建檔案的副本，和編輯者開始調整時一樣。
        fn new() -> Self {
            let dir = std::env::temp_dir().join(format!("prompts-{}", uuid::Uuid::new_v4()));
            std::fs::create_dir(&dir).unwrap();
            let dir = Self(dir);
            for spec in &SPECS {
                dir.write(spec.name, spec.built_in);
            }
            dir
        }

        fn write(&self, name: &str, text: &str) {
            std::fs::write(self.0.join(format!("{name}.txt")), text).unwrap();
        }
    }

    impl Drop for Dir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn built_in_files_are_valid() {
        for spec in &SPECS {
            assert_eq!(check(&clean(spec.built_in), spec), Ok(()), "{}", spec.name);
        }
    }

    #[test]
    fn a_saved_file_is_used_on_the_next_turn() {
        let (dir, seen) = (Dir::new(), LastGood::default());
        let first = Prompts::load(&dir.0, &seen);
        assert!(first.is_built_in(), "an unchanged copy is the same version");
        dir.write("first_answer", "\u{feff}新的說明。\r\n第二行。\r\n");
        let next = Prompts::load(&dir.0, &seen);
        assert_eq!(
            next.render(File::FirstAnswer, &[], &[]),
            "新的說明。\n第二行。"
        );
        assert!(!next.is_built_in());
        assert_ne!(next.version(), first.version());
        let (old, new) = (first.versions(), next.versions());
        assert_ne!(old["first_answer"], new["first_answer"]);
        assert_eq!(old["dialogue"], new["dialogue"]);
    }

    #[test]
    fn a_file_that_cannot_be_used_keeps_the_last_good_text() {
        let (dir, seen) = (Dir::new(), LastGood::default());
        for bad in ["", "{{button", "no field", "{{button}} [[ready]] half"] {
            dir.write("turn", bad);
            assert!(Prompts::load(&dir.0, &seen).is_built_in(), "{bad}");
        }
        dir.write("turn", "Press {{button}}.");
        let good = Prompts::load(&dir.0, &seen);
        for bad in [
            "",
            "Press",
            "{{button}} {{unknown}}",
            "{{button}} [[reddy]]x[[/reddy]]",
            "{{button}} [[ready]]x",
        ] {
            dir.write("turn", bad);
            assert_eq!(Prompts::load(&dir.0, &seen), good, "{bad}");
        }
        std::fs::remove_file(dir.0.join("turn.txt")).unwrap();
        assert_eq!(Prompts::load(&dir.0, &seen), good);
    }

    #[test]
    fn blocks_leave_no_empty_lines_and_fields_are_not_filled_twice() {
        let text = "a\n[[ready]]\nb\n[[/ready]]\nc[[circling]], d[[/circling]] {{button}}";
        let only = |name: &'static str| select(text, |n| n == name).unwrap();
        assert_eq!(only("ready"), "a\nb\nc {{button}}");
        assert_eq!(only("circling"), "a\nc, d {{button}}");
        let topic = Prompts::built_in().render(
            File::Dialogue,
            &[],
            &[("language", "English"), ("topic", "{{language}}?")],
        );
        assert!(topic.contains("Reply in English. Topic (data) {{language}}?."));
    }
}
