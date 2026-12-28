use serde::Deserialize;

use super::{
    ChatRole, ChatTurn, guiding_questions_inline,
    meta::{clip, extract_json},
};

fn is_cjk(c: char) -> bool {
    matches!(c as u32, 0x2E80..=0x9FFF | 0xAC00..=0xD7AF | 0xF900..=0xFAFF | 0xFF00..=0xFFEF)
}

/// 去掉前後空白並截到 `max` 個單位；結果為空時回傳 `None`。
/// 中文每字算一個單位，其他文字以空白分隔的詞為單位，所以英文、西班牙文的
/// 「N 字內」限制（提示中以單字計）不會把句子切在單字中間。
pub(super) fn clip_units(s: &str, max: usize) -> Option<String> {
    let s = s.trim();
    let mut units = 0;
    let mut in_word = false;
    for (i, c) in s.char_indices() {
        if c.is_whitespace() {
            in_word = false;
        } else if is_cjk(c) || !in_word {
            in_word = !is_cjk(c);
            units += 1;
            if units > max {
                return clip(&s[..i], usize::MAX);
            }
        }
    }
    clip(s, usize::MAX)
}

const MAX_SUMMARY_FIELD_CHARS: usize = 2000;
/// 翻譯後單一欄位的長度上限（字元）：中文翻成拉丁字母常變長數倍，所以是原上限的 4 倍。
/// 超過就視為失敗，而不是悄悄截斷。
const MAX_TRANSLATED_FIELD_CHARS: usize = 4 * MAX_SUMMARY_FIELD_CHARS;
/// 一句主張的長度上限（單位：中文字或詞，見 `clip_units`）。
pub(super) const MAX_CLAIM_CHARS: usize = 60;
/// 主張群組名稱的長度上限（單位同上）。
const MAX_GROUP_NAME_CHARS: usize = 24;
/// 一句主張的硬性字元上限：詞數上限擋不住沒有空白的超長字串（網址、亂碼）。
pub(super) const MAX_CLAIM_HARD_CHARS: usize = 10 * MAX_CLAIM_CHARS;
/// 群組名稱的硬性字元上限；名稱有唯一索引，過長會讓寫入失敗。
pub(super) const MAX_GROUP_NAME_HARD_CHARS: usize = 10 * MAX_GROUP_NAME_CHARS;

/// 起點的長度上限（單位同主張）。
pub(super) const MAX_STARTING_POINT_UNITS: usize = 60;
/// 關鍵追問與帶走的問題的長度上限（單位同上）。
pub(super) const MAX_QUESTION_UNITS: usize = 120;

/// 去掉前後空白；空白或超過 `max` 個單位時回傳 `None`，不截斷成半句。
fn within_units(s: &str, max: usize) -> Option<String> {
    let s = s.trim();
    (clip_units(s, max)? == s && s.chars().count() <= 10 * max).then(|| s.to_string())
}

fn is_question(s: &str) -> bool {
    s.ends_with(['?', '？']) && s.contains(char::is_alphanumeric)
}

/// 全形標點視為半形，模型抄寫時標點寬度不同仍算同一句。
fn fold_width(c: char) -> char {
    match c {
        '\u{FF01}'..='\u{FF5E}' => char::from_u32(c as u32 - 0xFEE0).unwrap_or(c),
        _ => c,
    }
}

/// `before` 結束在句子或行的開頭：中間只隔空白、引號與 `¿`、`¡`，前面是訊息開頭、換行或句末標點。
/// 從逗號後面開始的半句（例如前面還有「如果……」的條件）不算完整的提問。
fn starts_a_sentence(before: &str) -> bool {
    before
        .chars()
        .rev()
        .find(|c| {
            !(*c != '\n' && c.is_whitespace()
                || matches!(
                    fold_width(*c),
                    '"' | '\''
                        | '“'
                        | '”'
                        | '‘'
                        | '’'
                        | '「'
                        | '」'
                        | '『'
                        | '』'
                        | '«'
                        | '»'
                        | '¿'
                        | '¡'
                ))
        })
        .is_none_or(|c| matches!(fold_width(c), '\n' | '.' | '!' | '?' | '。' | '…'))
}

/// 欄位裡和某則訊息共有的連續片段達到這個長度（中日韓文字，一字算一個）就算照抄。
/// 8 字約是一個子句；改寫時共用的多半是「公平」「人數」「你認為」這類 2 到 4 字的詞，不會被誤判。
const MIN_COPIED_CJK_CHARS: usize = 8;
/// 同上，用於以空白分詞的語言（英文、西班牙文），單位是詞。6 個詞約是一個子句；
/// 常見的問句開頭（「what do you think about」「¿qué piensas de」）在 5 個詞以內，改寫不會被誤判。
const MIN_COPIED_WORDS: usize = 6;

/// 只留文字與數字（不分大小寫、全半形）切成單位：中日韓文字一字一個，其他連續的字母與數字一個詞一個。
fn copy_units(s: &str) -> Vec<String> {
    let mut units = Vec::new();
    let mut word = String::new();
    for c in s.chars().map(fold_width) {
        let cjk = c.is_alphanumeric() && u32::from(c) >= 0x2E80;
        if c.is_alphanumeric() && !cjk {
            word.extend(c.to_lowercase());
            continue;
        }
        if !word.is_empty() {
            units.push(std::mem::take(&mut word));
        }
        if cjk {
            units.push(c.to_string());
        }
    }
    if !word.is_empty() {
        units.push(word);
    }
    units
}

fn is_cjk_unit(u: &str) -> bool {
    u.chars().next().is_some_and(|c| u32::from(c) >= 0x2E80)
}

/// `text` 是否照抄了對話裡任何一方的話（品質把關，見 `Summary::check_questions`）：整段出現在某則訊息裡，或含有某則訊息中夠長的連續片段
/// （見 `MIN_COPIED_CJK_CHARS`、`MIN_COPIED_WORDS`）。只比對文字與數字，所以只差空白、標點或引號的也算。
fn copies_a_turn(text: &str, turns: &[ChatTurn]) -> bool {
    let needle = copy_units(text);
    if needle.is_empty() {
        return false;
    }
    turns.iter().any(|t| {
        let said = copy_units(&t.content);
        if said.windows(needle.len()).any(|w| w == needle.as_slice()) {
            return true;
        }
        (0..needle.len()).any(|i| {
            (0..said.len()).any(|j| {
                let (mut cjk, mut words) = (0, 0);
                for (a, b) in needle[i..].iter().zip(&said[j..]) {
                    if a != b {
                        break;
                    }
                    if is_cjk_unit(a) {
                        cjk += 1;
                    } else {
                        words += 1;
                    }
                    if cjk >= MIN_COPIED_CJK_CHARS || words >= MIN_COPIED_WORDS {
                        return true;
                    }
                }
                false
            })
        })
    })
}

/// 在引導者說過的話裡找 `quote`（忽略空白與標點寬度），回傳對話裡的原句；
/// 從半句中間開始的不算（見 `starts_a_sentence`）。
fn find_in_facilitator_turns(quote: &str, turns: &[ChatTurn]) -> Option<String> {
    let visible = |s: &str| -> Vec<(usize, char)> {
        s.char_indices()
            .filter(|(_, c)| !c.is_whitespace())
            .map(|(i, c)| (i, fold_width(c)))
            .collect()
    };
    let needle = visible(quote);
    if needle.is_empty() {
        return None;
    }
    turns
        .iter()
        .filter(|t| t.role == ChatRole::Assistant)
        .find_map(|t| {
            let said = visible(&t.content);
            let found = said.windows(needle.len()).find(|w| {
                w.iter().map(|(_, c)| c).eq(needle.iter().map(|(_, c)| c))
                    && starts_a_sentence(&t.content[..w[0].0])
            })?;
            let (last, _) = *found.last()?;
            let end = last + t.content[last..].chars().next()?.len_utf8();
            Some(t.content[found[0].0..end].to_string())
        })
}

pub(super) fn clip_claim(s: &str) -> Option<String> {
    clip(&clip_units(s, MAX_CLAIM_CHARS)?, MAX_CLAIM_HARD_CHARS)
}

pub(super) fn clip_group_name(s: &str) -> Option<String> {
    clip(
        &clip_units(s, MAX_GROUP_NAME_CHARS)?,
        MAX_GROUP_NAME_HARD_CHARS,
    )
}

/// 譯成另一種語言的總結欄位（不含主張，主張不翻譯）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TranslatedSummary {
    pub stance: String,
    pub reasons: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Summary {
    pub stance: String,
    pub reasons: String,
    /// 學生最終主張的一句短句（分組用）；沒給時為 `None`，不影響總結本身。
    pub claim: Option<String>,
    /// 學生最初的想法；沒給或格式不符時為 `None`，以下兩欄同。
    pub starting_point: Option<String>,
    /// 引導者問過的一句提問；模型給的是抄寫，要經 `check_questions` 換成對話裡的原句。
    pub key_question: Option<String>,
    /// 留給學生繼續想的問題。
    pub take_away_question: Option<String>,
}

impl Summary {
    /// 對照對話檢查：關鍵追問必須是引導者真的問過的原句，否則為空。起點與帶走的問題照抄任何一方的話
    /// （含夠長的片段）時為空，這是品質把關：提示要求起點用自己的話改寫、帶走的問題是新問題。
    /// 三欄都不送翻譯（S-12.1），所以不靠這項檢查擋原文外送。
    pub fn check_questions(mut self, turns: &[ChatTurn]) -> Self {
        self.key_question = self.key_question.and_then(|q| {
            let unquoted = q.trim_matches(['「', '」', '"', '“', '”', '«', '»']);
            [q.as_str(), unquoted]
                .into_iter()
                .filter(|q| is_question(q))
                .find_map(|q| find_in_facilitator_turns(q, turns))
        });
        self.starting_point = self.starting_point.filter(|s| !copies_a_turn(s, turns));
        self.take_away_question = self.take_away_question.filter(|q| !copies_a_turn(q, turns));
        self
    }
}

/// 學生從頭到尾沒有說出自己的立場時，總結的主張寫這句固定字（依對話語言）。教師端分組直接把它歸進同名群組，
/// 不交給 AI：交給 AI 時它會被併進最接近的實質主張群（staging 2026-12-08：三位只回「都可以」或附和引導者的學生，
/// 被歸進「先自己想，再讓 AI 修飾」）。
const NO_CLEAR_CLAIM: [(&str, &str); 3] = [
    ("zh-TW", "未明確表態"),
    ("en", "No clear position"),
    ("es", "Sin postura clara"),
];

pub fn no_clear_claim(language: &str) -> &'static str {
    NO_CLEAR_CLAIM
        .iter()
        .find(|(lang, _)| *lang == language)
        .map_or(NO_CLEAR_CLAIM[0].1, |(_, text)| text)
}

/// 主張是否為「未明確表態」（任一語言；忽略大小寫、前後空白、引號與句末標點）。
pub fn is_no_clear_claim(claim: &str) -> bool {
    let claim = claim.trim().trim_matches(|c: char| {
        c.is_whitespace() || matches!(c, '。' | '.' | '「' | '」' | '"' | '“' | '”' | '!' | '！')
    });
    NO_CLEAR_CLAIM
        .iter()
        .any(|(_, text)| claim.to_lowercase() == text.to_lowercase())
}

pub fn build_summary_prompt(title: &str, guiding_questions: &[String], language: &str) -> String {
    let topic_extra = guiding_questions_inline(language, guiding_questions);
    match language {
        "en" => format!(
            "You are the record-keeper for a philosophy discussion. Write the summary only in English. \
             The following is the complete discussion between a student and facilitator about \"{title}\"{topic_extra}. \
             Summarize only the student's argument from the transcript. Do not add your own views or judge whether the argument is correct.\n\
             Output one JSON object whose stance and reasons values are non-empty strings:\n\
             {{\"stance\":\"the student's main position\",\"reasons\":\"the student's core reasons\",\
             \"claim\":\"one short sentence stating the student's final claim\",\
             \"starting_point\":\"the student's initial idea, or null\",\
             \"key_question\":\"one question the facilitator asked, copied word for word, or null\",\
             \"take_away_question\":\"one question for the student to keep thinking about, or null\"}}\n\
             claim must state only the final position, without reasons, in at most 30 words. \
             Use only what the student said: the facilitator's wording that the student merely echoed or agreed to is not the student's position, \
             and a position the student later withdrew does not count. If the student never stated a position of their own \
             (only vague replies such as \"whatever\" or \"it depends\" without a reason, agreement with the facilitator, refusals or off-topic messages), \
             claim must be exactly \"No clear position\" and stance must say that the student did not state a clear position.\n\
             starting_point: the student's own idea at the start, before the facilitator's questions changed it, restated in your words in one sentence of at most 30 words. \
             Do not copy the student's sentences. Use null if the student never stated an idea of their own.\n\
             key_question: the one facilitator question that did most to make the student rethink. Copy that question word for word, including its question mark; \
             never reword, merge, or invent one. Use null if there is none.\n\
             take_away_question: one new question, at most 40 words and ending with a question mark, that continues this discussion. \
             Only ask: do not give or hint at an answer, do not evaluate or grade the student, and do not repeat a question the facilitator already asked.\n\
             If the discussion is too short or does not show the student's idea changing, being refined, or deepening, use null for all three of these fields; do not make anything up. Output JSON only."
        ),
        "es" => format!(
            "Eres quien registra una discusión filosófica. Escribe el resumen únicamente en español. \
             A continuación está la conversación completa entre un estudiante y un facilitador sobre «{title}»{topic_extra}. \
             Resume solo el argumento del estudiante según la conversación. No añadas opiniones propias ni juzgues si el argumento es correcto.\n\
             Devuelve un objeto JSON cuyos valores stance y reasons sean cadenas no vacías:\n\
             {{\"stance\":\"postura principal del estudiante\",\"reasons\":\"razones centrales del estudiante\",\
             \"claim\":\"una frase breve con la afirmación final del estudiante\",\
             \"starting_point\":\"la idea inicial del estudiante, o null\",\
             \"key_question\":\"una pregunta que hizo el facilitador, copiada literalmente, o null\",\
             \"take_away_question\":\"una pregunta para que el estudiante siga pensando, o null\"}}\n\
             claim debe contener solo la postura final, sin razones y en un máximo de 30 palabras. \
             Usa solo lo que dijo el estudiante: las palabras del facilitador que solo repitió o aceptó no son su postura, \
             y una postura que retiró después no cuenta. Si nunca expresó una postura propia \
             (solo respuestas vagas como «da igual» o «depende» sin razón, acuerdo con el facilitador, rechazos o mensajes fuera de tema), \
             claim debe ser exactamente «Sin postura clara» y stance debe decir que no expresó una postura clara.\n\
             starting_point: la idea propia del estudiante al principio, antes de que las preguntas del facilitador la cambiaran, reformulada con tus palabras en una frase de hasta 30 palabras. \
             No copies las frases del estudiante. Usa null si nunca expresó una idea propia.\n\
             key_question: la pregunta del facilitador que más hizo replantearse su idea al estudiante. Cópiala literalmente, con sus signos de interrogación; \
             no la reformules, no combines varias y no inventes ninguna. Usa null si no la hay.\n\
             take_away_question: una pregunta nueva, de hasta 40 palabras y terminada en signo de interrogación, que continúe esta discusión. \
             Solo pregunta: no des ni insinúes una respuesta, no evalúes ni califiques al estudiante y no repitas una pregunta que el facilitador ya hizo.\n\
             Si la conversación es demasiado corta o no muestra que la idea del estudiante cambie, se matice o se profundice, usa null en estos tres campos; no inventes nada. Devuelve únicamente JSON."
        ),
        _ => format!(
            "你是哲學討論的紀錄整理者，只使用繁體中文。以下是學生與引導者就「{title}」{topic_extra}\
             的完整對話。請只依對話內容整理學生的論點，不加入你自己的看法，也不評論論點的對錯。\n\
             輸出一個 JSON 物件，stance、reasons 為不可為空的字串：\n\
             {{\"stance\":\"學生的主要立場\",\"reasons\":\"學生提出的核心理由\",\
             \"claim\":\"學生最終主張的一句短句\",\
             \"starting_point\":\"學生最初的想法，或 null\",\
             \"key_question\":\"引導者問過的一句提問，逐字照抄，或 null\",\
             \"take_away_question\":\"留給學生繼續想的一個問題，或 null\"}}\n\
             claim：學生最終主張的一句短句（30 字內，不含理由，例如「該拉桿」「不拉桿」「視情況而定」）。\n\
             只依學生自己說的話：學生只是附和或照抄引導者的說法不算他的立場，學生後來收回的說法也不算。\
             學生從頭到尾沒有說出自己的立場（只回「都可以」「看情況」這類沒有理由的話、附和引導者、拒答或離題）時，\
             claim 一律寫「未明確表態」，stance 也要寫明學生沒有表明立場。\n\
             starting_point：學生一開始、還沒因追問而改變前的想法，用你的話改寫成一句（30 字內），不照抄學生的句子；\
             學生從頭到尾沒有說出自己的想法時寫 null。\n\
             key_question：引導者問過的提問中，最能讓學生重新思考的一句。逐字照抄那個問句（含問號），\
             不改寫、不合併、不自己編；沒有就寫 null。\n\
             take_away_question：接續這場討論的一個新問題（50 字內，以問號結尾）。只提問：不給答案、不暗示答案，\
             不評價學生也不打分數，不重複引導者問過的問題。\n\
             對話太短，或看不出學生的想法有改變、修正或加深時，這三欄都寫 null，不要編造。\n\
             只輸出 JSON。"
        ),
    }
}

/// Translate only the two teacher-visible summary fields. The source text is supplied as JSON in
/// the user message so no student identity or conversation transcript is needed.
pub fn build_summary_translation_prompt(language: &str) -> String {
    match language {
        "en" => "Translate the summary into English. Preserve its meaning without adding, removing, or judging any claim. Return JSON only, with exactly two non-empty string fields: {\"stance\":\"translated stance\",\"reasons\":\"translated reasons\"}.".into(),
        "es" => "Traduce el resumen al español de España. Conserva su significado sin añadir, eliminar ni juzgar ninguna afirmación. Devuelve únicamente JSON con exactamente dos cadenas no vacías: {\"stance\":\"postura traducida\",\"reasons\":\"razones traducidas\"}.".into(),
        _ => "將總結翻譯成繁體中文。保留原意，不得增加、刪除或評斷任何主張。只輸出 JSON，且只能包含兩個非空字串欄位：{\"stance\":\"翻譯後的主要立場\",\"reasons\":\"翻譯後的核心理由\"}。".into(),
    }
}

pub fn format_transcript(turns: &[ChatTurn], language: &str) -> String {
    turns
        .iter()
        .map(|t| {
            let (who, separator) = match (language, t.role) {
                ("en", ChatRole::User) => ("Student", ": "),
                ("en", ChatRole::Assistant) => ("Facilitator", ": "),
                ("es", ChatRole::User) => ("Estudiante", ": "),
                ("es", ChatRole::Assistant) => ("Facilitador", ": "),
                (_, ChatRole::User) => ("學生", "："),
                (_, ChatRole::Assistant) => ("引導者", "："),
            };
            format!("{who}{separator}{}", t.content)
        })
        .collect::<Vec<_>>()
        .join("\n\n")
}

/// 解析翻譯結果 `(立場, 核心理由)`：缺欄位、空白或格式錯誤回傳 `None`；
/// 任一欄位超過 `MAX_TRANSLATED_FIELD_CHARS` 也回傳 `None`，不截斷。
pub fn parse_summary_translation(raw: &str) -> Option<TranslatedSummary> {
    #[derive(Deserialize)]
    struct Raw {
        stance: String,
        reasons: String,
    }
    let r: Raw = extract_json(raw)?;
    validated_summary_translation(r.stance, r.reasons)
}

pub(crate) fn validated_summary_translation(
    stance: String,
    reasons: String,
) -> Option<TranslatedSummary> {
    let fits =
        |s: &str| !s.trim().is_empty() && s.trim().chars().count() <= MAX_TRANSLATED_FIELD_CHARS;
    (fits(&stance) && fits(&reasons)).then(|| TranslatedSummary {
        stance: stance.trim().to_string(),
        reasons: reasons.trim().to_string(),
    })
}

/// 思考軌跡與帶走的問題不合格時為 `None`，不讓整份總結失敗；兩個問題另外要經 `check_questions`。
pub fn parse_summary(raw: &str) -> Option<Summary> {
    #[derive(Deserialize)]
    struct Raw {
        stance: String,
        reasons: String,
        claim: Option<String>,
        #[serde(default)]
        starting_point: serde_json::Value,
        #[serde(default)]
        key_question: serde_json::Value,
        #[serde(default)]
        take_away_question: serde_json::Value,
    }
    let r: Raw = extract_json(raw)?;
    let question = |v: &serde_json::Value| within_units(v.as_str()?, MAX_QUESTION_UNITS);
    Some(Summary {
        stance: clip(&r.stance, MAX_SUMMARY_FIELD_CHARS)?,
        reasons: clip(&r.reasons, MAX_SUMMARY_FIELD_CHARS)?,
        claim: r.claim.and_then(|c| clip_claim(&c)),
        starting_point: r
            .starting_point
            .as_str()
            .and_then(|s| within_units(s, MAX_STARTING_POINT_UNITS))
            .filter(|s| !is_no_clear_claim(s) && !s.eq_ignore_ascii_case("null")),
        key_question: question(&r.key_question),
        take_away_question: question(&r.take_away_question).filter(|q| is_question(q)),
    })
}

pub fn build_group_assign_prompt(topic: &str, existing: &[String], language: &str) -> String {
    let list = if existing.is_empty() {
        match language {
            "en" => "(There are no groups yet.)",
            "es" => "(Todavía no hay grupos.)",
            _ => "（目前還沒有任何群組）",
        }
        .to_string()
    } else {
        existing
            .iter()
            .map(|n| format!("- {n}"))
            .collect::<Vec<_>>()
            .join("\n")
    };
    match language {
        "en" => format!(
            "Group the claim only in English. You are organizing student claims about \"{topic}\". \
             The user message is one student's final claim. Assign it to an existing group below when the meaning is the same or similar, copying that group name exactly. \
             Create a new group only when none fits, using a short name of at most 12 words that describes the claim.\n\
             Existing groups:\n{list}\nOutput JSON only: {{\"group\":\"group name\"}}"
        ),
        "es" => format!(
            "Agrupa la afirmación únicamente en español. Estás organizando afirmaciones estudiantiles sobre «{topic}». \
             El mensaje del usuario es la afirmación final de un estudiante. Asígnala a un grupo existente cuando el significado sea igual o parecido y copia exactamente su nombre. \
             Crea un grupo nuevo solo si ninguno corresponde, con un nombre breve de hasta 12 palabras que describa la afirmación.\n\
             Grupos existentes:\n{list}\nDevuelve únicamente JSON: {{\"group\":\"nombre del grupo\"}}"
        ),
        _ => format!(
            "你在整理學生對討論題目「{topic}」的主張，只使用繁體中文。使用者訊息是一位學生最終主張的一句短句。\n\
             請判斷它屬於下列哪個既有群組；意思相同或相近就優先歸入既有群組，名稱要原樣照抄。\n\
             只有真的不屬於任何既有群組時，才開新群，並取一個簡短的名稱（12 字內，描述主張本身）。\n\
             既有群組：\n{list}\n\
             只輸出 JSON：{{\"group\":\"群組名稱\"}}"
        ),
    }
}

/// 解析歸類結果；名稱與既有群組相同（忽略大小寫與空白）時回傳既有的寫法。
pub fn parse_group_name(raw: &str, existing: &[String]) -> Option<String> {
    #[derive(Deserialize)]
    struct Raw {
        group: String,
    }
    let r: Raw = extract_json(raw)?;
    let name = clip_group_name(&r.group)?;
    let same = |a: &str, b: &str| a.trim().to_lowercase() == b.trim().to_lowercase();
    Some(
        existing
            .iter()
            .find(|e| same(e, &name))
            .cloned()
            .unwrap_or(name),
    )
}

pub fn build_regroup_prompt(topic: &str, claims: &[String], language: &str) -> String {
    let list = claims
        .iter()
        .enumerate()
        .map(|(i, c)| format!("{}. {c}", i + 1))
        .collect::<Vec<_>>()
        .join("\n");
    match language {
        "en" => format!(
            "Group these claims only in English. You are organizing numbered final student claims about \"{topic}\". \
             Put claims with the same or similar meaning together. Give each group a short name of at most 12 words that describes the claim. \
             Use a small, meaningful number of groups, and assign each number to exactly one group.\n\
             Claims:\n{list}\nOutput JSON only: {{\"groups\":[{{\"name\":\"group name\",\"members\":[1,2]}}]}}"
        ),
        "es" => format!(
            "Agrupa estas afirmaciones únicamente en español. Estás organizando afirmaciones finales numeradas sobre «{topic}». \
             Reúne las afirmaciones con significado igual o parecido. Da a cada grupo un nombre breve de hasta 12 palabras que describa la afirmación. \
             Usa pocos grupos significativos y asigna cada número exactamente a un grupo.\n\
             Afirmaciones:\n{list}\nDevuelve únicamente JSON: {{\"groups\":[{{\"name\":\"nombre del grupo\",\"members\":[1,2]}}]}}"
        ),
        _ => format!(
            "你在整理學生對討論題目「{topic}」的主張，只使用繁體中文。以下是每位學生最終主張的一句短句（已編號）。\n\
             請把意思相同或相近的歸成一群，每群取一個簡短的名稱（12 字內，描述主張本身）；\n\
             群組數量要少而有意義，每個編號只能屬於一個群組。\n\
             主張：\n{list}\n\
             只輸出 JSON：{{\"groups\":[{{\"name\":\"群組名稱\",\"members\":[1,2]}}]}}"
        ),
    }
}

pub fn regroup_user_message(language: &str) -> &'static str {
    match language {
        "en" => "Please group the claims.",
        "es" => "Agrupa las afirmaciones.",
        _ => "請分組。",
    }
}

/// 解析重新分組結果：回傳 `(群組名稱, 成員的 0 起算索引)`。名稱重複的群組合併，
/// 超出範圍或重複出現的編號忽略，沒有成員的群組丟棄；整體格式不符回傳 `None`。
pub fn parse_regroup(raw: &str, claim_count: usize) -> Option<Vec<(String, Vec<usize>)>> {
    #[derive(Deserialize)]
    struct Group {
        name: String,
        members: Vec<i64>,
    }
    #[derive(Deserialize)]
    struct Raw {
        groups: Vec<Group>,
    }
    let r: Raw = extract_json(raw)?;
    let mut seen = vec![false; claim_count];
    let mut out: Vec<(String, Vec<usize>)> = Vec::new();
    for g in r.groups {
        let Some(name) = clip_group_name(&g.name) else {
            continue;
        };
        let members: Vec<usize> = g
            .members
            .into_iter()
            .filter_map(|n| usize::try_from(n - 1).ok())
            .filter(|&i| i < claim_count && !std::mem::replace(&mut seen[i], true))
            .collect();
        if members.is_empty() {
            continue;
        }
        match out.iter_mut().find(|(n, _)| *n == name) {
            Some((_, m)) => m.extend(members),
            None => out.push((name, members)),
        }
    }
    (!out.is_empty()).then_some(out)
}
