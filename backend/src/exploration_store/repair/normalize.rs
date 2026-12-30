//! R3.20. Deterministic normalisation of one metadata batch, run before validation.
//!
//! Only facts Rust can check are used: the student's exact text, the delivered reply and
//! the ledger before this turn. Nothing here decides what the student meant. When more than
//! one correction is possible the batch is left alone, so validation (and, where allowed,
//! the model) still sees the original. The untouched input stays in `evaluations.batch` or
//! `jobs.original_batch`; `debug.normalization` lists which rule touched which field.
use super::patch::{fold_spans, folded};
use crate::{
    argument_registry::{Debt, Registry, bounded, key},
    dialogue_scoring::Progress,
    exploration_events::{DebtType, EventType, SCHEMA_VERSION},
    exploration_references::LocalReferences,
    exploration_store::Context,
};
use serde_json::{Value, json};

/// Recorded with every managed evaluation so results before and after are never mixed.
pub(crate) const LEDGER_VERSION: &str = "R3.24";
/// A longer message is not a short answer: the model must quote part of it exactly.
const SHORT_ANSWER_CHARS: usize = 12;
const NEGATIONS: &str = "不沒没別别未無无非";
const QUESTION_MARKS: [char; 3] = ['?', '？', '¿'];

pub(crate) struct Normalized {
    pub value: Value,
    pub changes: Vec<Value>,
}

impl Normalized {
    fn note(&mut self, rule: &str, path: String) {
        self.changes.push(json!({"rule":rule,"path":path}));
    }
}

pub(crate) fn normalize(raw: &Value, c: &Context) -> Normalized {
    let mut out = Normalized {
        value: raw.clone(),
        changes: Vec::new(),
    };
    // The size limit applies to what the model sent, never to a shortened copy.
    if !raw.is_object() || raw.to_string().len() > 24_000 {
        return out;
    }
    let ledger = LocalReferences::new(&c.registry).prompt_registry(&c.registry);
    fill_server_fields(
        &mut out.value,
        c.registry.parameters.validated_evidence_updates,
    );
    exact_evidence(&mut out, c);
    let merged = one_event_per_quote(&mut out);
    lines_repeating_an_event(&mut out);
    invalidated_events(&mut out, &ledger);
    question_complained_about(&mut out, &ledger, &c.student_text);
    let merged = message_without_a_view(&mut out, &c.student_text, &ledger) || merged;
    let merged = resolved_without_an_answer(&mut out, &ledger) || merged;
    question_on_closed_debt(&mut out, &ledger);
    source_events(&mut out, &ledger);
    let merged = restated_answer(&mut out, &ledger) || merged;
    if merged || out.value.get("progress_class").is_none() {
        out.value["progress_class"] = json!(supported_progress(&out.value, &ledger));
    }
    out
}

/// Fields the model is no longer asked for (`policy::slim`). A value it still sends is kept.
fn fill_server_fields(b: &mut Value, evidence_links: bool) {
    let missing = |b: &Value, field: &str| b.get(field).is_none();
    if missing(b, "schema_version") {
        b["schema_version"] = json!(SCHEMA_VERSION);
    }
    // Only read by the shadow rules, never by the local ledger.
    if missing(b, "major_change") {
        b["major_change"] = json!(false);
    }
    for event in objects(b, "events") {
        if missing(event, "previous_question_id") {
            event["previous_question_id"] = Value::Null;
        }
    }
    if !evidence_links {
        for op in objects(b, "debt_operations") {
            if op["op"] == "RESOLVE" {
                op["supporting_event"] = Value::Null;
                op["resolution_reason"] = Value::Null;
            }
        }
    }
}

fn objects<'a>(b: &'a mut Value, group: &str) -> impl Iterator<Item = &'a mut Value> {
    b.get_mut(group)
        .and_then(Value::as_array_mut)
        .into_iter()
        .flatten()
        .filter(|v| v.is_object())
}

/// Every quote in the batch, in order.
pub(super) fn evidence(b: &Value) -> impl Iterator<Item = &str> {
    ["branch_operations", "events", "debt_operations"]
        .into_iter()
        .flat_map(|group| list(b, group))
        .filter_map(|item| item["evidence"].as_str())
}

fn list<'a>(b: &'a Value, group: &str) -> &'a [Value] {
    b[group].as_array().map(Vec::as_slice).unwrap_or_default()
}

// Evidence -------------------------------------------------------------------

fn exact_evidence(out: &mut Normalized, c: &Context) {
    for group in ["branch_operations", "events", "debt_operations"] {
        for i in 0..list(&out.value, group).len() {
            let Some(quote) = out.value[group][i]["evidence"].as_str() else {
                continue;
            };
            if c.student_text.contains(quote) {
                continue;
            }
            let Some(exact) = same_words(&c.student_text, quote) else {
                continue;
            };
            out.value[group][i]["evidence"] = json!(exact);
            out.note("evidence_punctuation", format!("/{group}/{i}/evidence"));
        }
    }
    // Two events whose quotes differ only at the edges ("公平", "公平。") use one quote.
    for j in 1..list(&out.value, "events").len() {
        let events = list(&out.value, "events");
        let Some(quote) = events[j]["evidence"].as_str() else {
            continue;
        };
        let earlier = events[..j]
            .iter()
            .filter_map(|e| e["evidence"].as_str())
            .find(|e| *e != quote && !core(e).is_empty() && core(e) == core(quote))
            .map(str::to_owned);
        if let Some(earlier) = earlier {
            out.value["events"][j]["evidence"] = json!(earlier);
            out.note("evidence_punctuation", format!("/events/{j}/evidence"));
        }
    }
}

/// The student said 「我不會說」, the quote is 「會說」 and the claim made from it says that they would.
/// 「會不會說」 and a double negative such as 「不是不會說」 are no such case, and neither is a quote
/// that also stands somewhere without the negation.
pub(super) fn loses_negation(student: &str, quote: &str, claim: &str) -> bool {
    const RIGHT_BEFORE: [char; 6] = ['不', '沒', '没', '未', '無', '无'];
    let Some(first) = quote.chars().next() else {
        return false;
    };
    if claim.chars().any(|c| NEGATIONS.contains(c)) || RIGHT_BEFORE.contains(&first) {
        return false;
    }
    let mut found = student.match_indices(quote).peekable();
    found.peek().is_some()
        && found.all(|(at, _)| {
            let mut before = student[..at].chars().rev();
            before.next().is_some_and(|c| RIGHT_BEFORE.contains(&c))
                && !before.take(3).any(|c| c == first || NEGATIONS.contains(c))
        })
}

fn is_mark(c: char) -> bool {
    matches!(
        c,
        '.' | ',' | '!' | '?' | ':' | ';' | '；' | '、' | '"' | '\'' | '…' | ' '
    )
}

fn core(s: &str) -> String {
    folded(s).trim_matches(is_mark).to_owned()
}

/// The same words with other spacing, quotation marks or full-width punctuation. The match
/// must be unique, and must not cut a negation or a Latin word in half.
fn same_words<'a>(student: &'a str, quote: &str) -> Option<&'a str> {
    let needle: Vec<char> = core(quote).chars().collect();
    if !needle.iter().any(|c| c.is_alphanumeric()) {
        return None;
    }
    let text = fold_spans(student);
    let mut hits = (0..(text.len() + 1).saturating_sub(needle.len()))
        .filter(|&i| needle.iter().zip(&text[i..]).all(|(a, (b, _))| a == b));
    let start = hits.next()?;
    if hits.next().is_some() {
        return None;
    }
    let end = start + needle.len();
    let joined = |a: usize, b: usize| {
        text.get(a)
            .zip(text.get(b))
            .is_some_and(|((x, _), (y, _))| x.is_ascii_alphanumeric() && y.is_ascii_alphanumeric())
    };
    if start > 0 {
        let before = text[start - 1].0;
        if NEGATIONS.contains(before) || joined(start - 1, start) {
            return None;
        }
    }
    if joined(end - 1, end) {
        return None;
    }
    Some(&student[text[start].1.start..text[end - 1].1.end])
}

/// "會" quoted as "我會檢舉": what the quote adds to a short answer, when all of it comes from the
/// question. Whether the added words fit the answer is a question of meaning, so the quote is
/// not corrected here; the turn is recorded again.
pub(super) fn borrowed_words(student: &str, quote: &str, question: Option<&str>) -> Option<String> {
    let answer = core(student);
    if answer.is_empty() || answer.chars().count() > SHORT_ANSWER_CHARS {
        return None;
    }
    let quote = core(quote);
    let quote = if answer.starts_with('我') {
        quote.as_str()
    } else {
        quote.strip_prefix('我').unwrap_or(&quote)
    };
    let added = quote.strip_prefix(answer.as_str())?;
    if answer.ends_with(|c: char| c.is_ascii_alphanumeric())
        && added.starts_with(|c: char| c.is_ascii_alphanumeric())
    {
        return None;
    }
    let added = added.trim_matches(is_mark);
    (!added.is_empty() && folded(question?).contains(added)).then(|| added.to_lowercase())
}

// Events ---------------------------------------------------------------------

/// One quote can only count once. The same fact listed twice is kept once. Two different facts
/// from one quote are not decided here: keeping either would let the order of the list choose
/// what the student meant.
fn one_event_per_quote(out: &mut Normalized) -> bool {
    let mut merged = false;
    // Paths in the audit refer to positions in the original batch.
    let mut origin: Vec<usize> = (0..list(&out.value, "events").len()).collect();
    while let Some(drop) = repeated_quote(&out.value) {
        let Some(events) = out.value["events"].as_array_mut() else {
            break;
        };
        events.remove(drop);
        let original = origin.remove(drop);
        shift_references(&mut out.value, "event:", drop);
        out.note("event_same_quote", format!("/events/{original}"));
        merged = true;
    }
    merged
}

fn repeated_quote(b: &Value) -> Option<usize> {
    let events = list(b, "events");
    let debts = list(b, "debt_operations");
    // Which event supports a RESOLVE can be implicit.
    if debts.iter().any(|op| op["op"] == "RESOLVE") {
        return None;
    }
    let free = |i: usize| {
        let reference = format!("event:{i}");
        let claims_new_line = events[i]["kind"] == "CORE_CLAIM"
            && list(b, "branch_operations")
                .iter()
                .any(|op| op["op"] == "ADD" && op["reference"] == events[i]["branch"]);
        !claims_new_line
            && !debts
                .iter()
                .any(|op| op["source_event"] == reference.as_str())
    };
    for (j, later) in events.iter().enumerate() {
        for (i, earlier) in events[..j].iter().enumerate() {
            let same = |field: &str| {
                matches!((earlier[field].as_str(), later[field].as_str()),
                    (Some(a), Some(b)) if key(a) == key(b))
            };
            if ["evidence", "proposition", "kind", "branch"]
                .into_iter()
                .all(same)
            {
                return [j, i].into_iter().find(|&k| free(k));
            }
        }
    }
    None
}

/// After removing entry `removed`, later zero-based references move down by one.
fn shift_references(b: &mut Value, prefix: &str, removed: usize) {
    let shift = |slot: &mut Value| {
        if let Some(n) = index(slot, prefix)
            && n > removed
        {
            *slot = json!(format!("{prefix}{}", n - 1));
        }
    };
    if prefix == "event:" {
        for op in objects(b, "debt_operations") {
            for field in ["source_event", "supporting_event"] {
                if let Some(slot) = op.get_mut(field) {
                    shift(slot);
                }
            }
        }
    } else if let Some(slot) = b.pointer_mut("/next_question/debt") {
        shift(slot);
    }
}

fn index(reference: &Value, prefix: &str) -> Option<usize> {
    reference.as_str()?.strip_prefix(prefix)?.parse().ok()
}

fn same_fact(a: &Value, branch: &str, proposition: &str) -> bool {
    a["branch"] == branch
        && a["proposition"]
            .as_str()
            .is_some_and(|p| key(p) == key(proposition))
}

/// Where the fact stated by `events[n]` lives after validation: the registry does not store
/// the same fact twice, so a restated one keeps its earlier reference.
fn stored_reference(b: &Value, ledger: &Registry, n: usize) -> Option<String> {
    let events = list(b, "events");
    let event = events.get(n)?;
    let branch = event["branch"].as_str()?;
    let proposition = event["proposition"].as_str()?;
    if let Some(known) = ledger
        .events
        .iter()
        .find(|e| e.active && e.branch == branch && key(&e.proposition) == key(proposition))
        && !invalidated(b, &known.id)
    {
        return Some(known.id.clone());
    }
    let first = events[..n]
        .iter()
        .position(|e| same_fact(e, branch, proposition))
        .unwrap_or(n);
    Some(format!("event:{first}"))
}

fn invalidated(b: &Value, id: &str) -> bool {
    list(b, "branch_operations").iter().any(|op| {
        op["invalidate_events"]
            .as_array()
            .is_some_and(|ids| ids.iter().any(|v| v == id))
    })
}

fn supported_progress(b: &Value, ledger: &Registry) -> Progress {
    list(b, "events")
        .iter()
        .enumerate()
        .filter(|(n, _)| stored_reference(b, ledger, *n) == Some(format!("event:{n}")))
        .filter_map(|(_, e)| serde_json::from_value::<EventType>(e["kind"].clone()).ok())
        .map(EventType::progress)
        .fold(Progress::NoProgress, |best, p| {
            if p.gain() > best.gain() { p } else { best }
        })
}

// Questions and debts --------------------------------------------------------

/// A clause of the reply starts like a request ("請你舉一個例子。", "談談你的理由。"). Used only to
/// have a turn looked at again, never to decide that nothing was asked.
pub(super) fn starts_a_request(reply: &str) -> bool {
    const CHINESE: [&str; 21] = [
        "請",
        "请",
        "談談",
        "谈谈",
        "說說",
        "说说",
        "聊聊",
        "舉",
        "举",
        "想想",
        "想一想",
        "想像",
        "想象",
        "試著",
        "试着",
        "試試",
        "试试",
        "告訴我",
        "告诉我",
        "描述",
        "分享",
    ];
    const LATIN: [&str; 14] = [
        "tell",
        "explain",
        "describe",
        "give",
        "consider",
        "imagine",
        "name",
        "dime",
        "dame",
        "cuéntame",
        "explica",
        "explícame",
        "describe",
        "imagina",
    ];
    const BUTTONS: [&str; 3] = ["結束討論", "end discussion", "terminar discusión"];
    let reply = folded(reply).to_lowercase();
    if reply.contains(QUESTION_MARKS) || BUTTONS.iter().any(|b| reply.contains(b)) {
        return false;
    }
    reply.split(['.', '!', ',', ';', '；', ':']).any(|clause| {
        let clause = clause.trim();
        let start = ["那麼", "那么", "那就", "那", "現在", "现在"]
            .iter()
            .find_map(|lead| clause.strip_prefix(lead))
            .unwrap_or(clause);
        CHINESE.iter().any(|w| start.starts_with(w))
            || start
                .split(|c: char| !c.is_alphanumeric())
                .next()
                .is_some_and(|w| LATIN.contains(&w))
    })
}

pub(super) fn has_question_mark(reply: &str) -> bool {
    reply.contains(QUESTION_MARKS)
}

/// The batch without its next question and the debt opened for it, for when nobody could say
/// what the reply asked. The student's own statements stay. A critical debt is a claim about
/// the student's reasoning, so a question tied to one is not removed.
pub(super) fn without_question(b: &Value) -> Option<Value> {
    let mut b = b.clone();
    if let Some(i) = index(&b["next_question"]["debt"], "debt:")
        && b["debt_operations"][i]["op"] == "OPEN"
    {
        if is_critical(&b["debt_operations"][i]) {
            return None;
        }
        remove_debt(&mut b, i);
    }
    b["next_question"] = Value::Null;
    Some(b)
}

/// Whether each event of the first recording is still there in the second one: on the same line,
/// unless it is a new one, with a quote that covers it or is part of it.
pub(super) fn keeps_events(first: &Value, second: &Value) -> bool {
    let mut left: Vec<&Value> = list(second, "events").iter().collect();
    list(first, "events").iter().all(|event| {
        let quote = event["evidence"].as_str().unwrap_or_default();
        let found = left.iter().position(|other| {
            // Recorded lines are B1, B2…; a new line has a name of its own in each recording.
            let recorded = [event, *other].iter().all(|e| {
                let number = e["branch"].as_str().and_then(|b| b.strip_prefix('B'));
                number.is_some_and(|n| n.parse::<u32>().is_ok())
            });
            let words = other["evidence"].as_str().unwrap_or_default();
            (!recorded || event["branch"] == other["branch"])
                && !words.is_empty()
                && (words.contains(quote) || quote.contains(words))
        });
        found.map(|i| left.remove(i)).is_some()
    })
}

/// The first recording with the question of the second. The question does not point to a debt:
/// those are numbered per recording.
pub(super) fn with_question_of(first: &Value, second: &Value) -> Value {
    let mut joined = first.clone();
    joined["next_question"] = second["next_question"].clone();
    if joined["next_question"].is_object() {
        joined["next_question"]["debt"] = Value::Null;
    }
    joined
}

/// What a background recording may do to the claims the ledger holds. Seeing them does not stop a
/// model from replacing a position with its exception, so the position stays unless the answer
/// names the words that take it back, and records a position on that line (a reason may come with
/// it, but a reason, a premise or an answer about one case alone is no change of position). Words
/// quoted for changing two lines do not say which one was meant, so both stay. What the student
/// said this turn is kept either way.
pub(super) fn keep_claims(answer: &Value, student: &str) -> (Value, Vec<Value>) {
    let mut out = Normalized {
        value: answer.clone(),
        changes: Vec::new(),
    };
    let taken_back = out
        .value
        .as_object_mut()
        .and_then(|fields| fields.remove("taken_back"));
    let named = taken_back
        .as_ref()
        .and_then(Value::as_str)
        .is_some_and(|quote| !quote.trim().is_empty() && student.contains(quote));
    let events = list(&out.value, "events").to_vec();
    let changing: Vec<Value> = list(&out.value, "branch_operations")
        .iter()
        .filter(|op| op["op"] != "ADD" || !op["supersedes"].is_null())
        .map(|op| op["evidence"].clone())
        .collect();
    let Some(ops) = out
        .value
        .get_mut("branch_operations")
        .and_then(Value::as_array_mut)
    else {
        return (out.value, out.changes);
    };
    let mut changes = Vec::new();
    let mut at = 0;
    ops.retain_mut(|op| {
        let path = format!("/branch_operations/{at}");
        at += 1;
        let adds = op["op"] == "ADD";
        if adds && op["supersedes"].is_null() {
            return true;
        }
        let line = if adds {
            &op["reference"]
        } else {
            &op["branch"]
        };
        let mut said = events.iter().filter(|e| e["branch"] == *line).peekable();
        let position = (op["op"] == "RETRACT" && said.peek().is_none())
            || said.any(|e| e["kind"] == "CORE_CLAIM" || e["kind"] == "CONTRADICTION_RESOLVED");
        let once = changing.iter().filter(|e| **e == op["evidence"]).count() == 1;
        if named && position && once && op["op"] != "MERGE" {
            return true;
        }
        changes.push(json!({"rule":"claim_kept","path":path}));
        if adds {
            op["supersedes"] = Value::Null;
        }
        adds
    });
    out.changes = changes;
    (out.value, out.changes)
}

/// A reason also added as a line of its own, with the same words and the same quote and nothing
/// recorded on it. The event already holds the fact, and an empty line would cost the turn.
fn lines_repeating_an_event(out: &mut Normalized) {
    let mut original = 0;
    let mut i = 0;
    while let Some(op) = list(&out.value, "branch_operations").get(i) {
        let b = &out.value;
        let line = &op["reference"];
        let same = |e: &Value, field: &str| {
            matches!((e[field].as_str(), op[field].as_str()),
                (Some(a), Some(b)) if key(a) == key(b))
        };
        let events = list(b, "events");
        let used = events
            .iter()
            .chain(list(b, "debt_operations"))
            .chain([&b["next_question"]])
            .any(|v| v["branch"] == *line)
            || list(b, "branch_operations")
                .iter()
                .any(|other| other["branch"] == *line || other["into"] == *line);
        let repeats = op["op"] == "ADD"
            && line.is_string()
            && op["supersedes"].is_null()
            && !used
            && events
                .iter()
                .any(|e| same(e, "proposition") && same(e, "evidence"));
        if repeats {
            if let Some(ops) = out.value["branch_operations"].as_array_mut() {
                ops.remove(i);
            }
            out.note(
                "line_repeats_event",
                format!("/branch_operations/{original}"),
            );
        } else {
            i += 1;
        }
        original += 1;
    }
}

/// "可以", "不行。", "對阿": an answer that says nothing without its question. Only the form is
/// checked; what the student said yes or no to is for the model to write out.
pub(super) fn is_bare_answer(proposition: &str) -> bool {
    const ANSWERS: [&str; 44] = [
        "會",
        "不會",
        "会",
        "不会",
        "可以",
        "不可以",
        "行",
        "不行",
        "對",
        "不對",
        "对",
        "不对",
        "是",
        "不是",
        "好",
        "不好",
        "要",
        "不要",
        "應該",
        "不應該",
        "应该",
        "不应该",
        "能",
        "不能",
        "有",
        "沒有",
        "没有",
        "同意",
        "不同意",
        "前者",
        "後者",
        "后者",
        "第一個",
        "第二個",
        "yes",
        "no",
        "yeah",
        "maybe",
        "the former",
        "the latter",
        "sí",
        "si",
        "嗯",
        "不",
    ];
    let folded = core(proposition).to_lowercase();
    let answer = folded.trim_end_matches(['啊', '阿', '呀', '吧', '喔', '哦', '啦', '的', '了']);
    ANSWERS.contains(&answer)
}

/// The student complains about the question instead of answering it, for example because they
/// answered it before. The reply moves on, so the ledger must not keep waiting: an open debt
/// makes later replies ask the same thing and holds the closing back.
fn question_complained_about(out: &mut Normalized, ledger: &Registry, student: &str) {
    if !ledger.parameters.guidance
        || out.value["student_added"] != "already_asked"
        || out.value["engagement"] == "refusal"
        || !bounded(student)
    {
        return;
    }
    let Some(debt) = pending_debt(ledger) else {
        return;
    };
    if list(&out.value, "debt_operations")
        .iter()
        .any(|op| op["debt"] == debt.id.as_str())
    {
        return;
    }
    let withdraw = json!({"op":"WITHDRAW","debt":debt.id,"evidence":student});
    if let Some(ops) = out.value["debt_operations"].as_array_mut() {
        ops.push(withdraw);
        let path = format!("/debt_operations/{}", ops.len() - 1);
        out.note("complaint_withdraws_question", path);
    }
}

/// Validation accepts a RESOLVE only with a statement of the right kind on the same line, and an
/// answer to a counterexample or a boundary only for the question that was just asked. One that
/// cannot pass is dropped alone, and the student's statements in the same batch are kept. When
/// every statement is on a new line, the line may be the mistake: that is left to a rebuild.
fn resolved_without_an_answer(out: &mut Normalized, ledger: &Registry) -> bool {
    let asked = ledger
        .pending_question
        .as_ref()
        .and_then(|q| q.debt.as_deref());
    let events = list(&out.value, "events").to_vec();
    let created: Vec<Value> = list(&out.value, "branch_operations")
        .iter()
        .filter(|op| op["op"] == "ADD")
        .map(|op| op["reference"].clone())
        .collect();
    let elsewhere = !events.is_empty() && events.iter().all(|e| created.contains(&e["branch"]));
    let unsupported = |d: &Debt| {
        !(elsewhere && asked == Some(d.id.as_str()))
            && !events.iter().any(|e| {
                e["branch"] == d.branch.as_str()
                    && d.kind
                        .required_events()
                        .iter()
                        .any(|k| e["kind"] == json!(k))
            })
    };
    let refused = |op: &Value| {
        op["op"] == "RESOLVE"
            && op["supporting_event"].is_null()
            && ledger.debts.iter().any(|d| {
                op["debt"] == d.id.as_str()
                    && d.status == "open"
                    && (unsupported(d)
                        || asked != Some(d.id.as_str())
                            && matches!(
                                d.kind,
                                DebtType::CounterexampleUnanswered | DebtType::BoundaryUnclear
                            ))
            })
    };
    let mut dropped = false;
    let mut original = 0;
    let mut i = 0;
    while let Some(op) = list(&out.value, "debt_operations").get(i) {
        if refused(op) {
            remove_debt(&mut out.value, i);
            out.note(
                "resolved_without_an_answer",
                format!("/debt_operations/{original}"),
            );
            dropped = true;
        } else {
            i += 1;
        }
        original += 1;
    }
    dropped
}

fn pending_debt(ledger: &Registry) -> Option<&Debt> {
    let id = ledger.pending_question.as_ref()?.debt.as_ref()?;
    ledger
        .debts
        .iter()
        .find(|d| d.id == *id && d.status == "open")
}

/// The debt that `settle_answered` closes on its own when this batch is applied.
fn settled_by_the_answer<'a>(b: &Value, ledger: &'a Registry) -> Option<&'a Debt> {
    pending_debt(ledger).filter(|debt| {
        ledger.parameters.settle_answered
            && b["engagement"] == "answer"
            && list(b, "events")
                .iter()
                .any(|e| e["branch"] == debt.branch.as_str())
    })
}

/// The next question cannot wait on a debt that this same turn closes, or the whole answer would
/// be thrown away with it. If one debt was opened for exactly this question, that is the one.
/// Otherwise it is an ordinary follow-up.
fn question_on_closed_debt(out: &mut Normalized, ledger: &Registry) {
    let q = &out.value["next_question"];
    let ops = list(&out.value, "debt_operations");
    let settled = settled_by_the_answer(&out.value, ledger);
    let closed = q["debt"].is_string()
        && (settled.is_some_and(|debt| q["debt"] == debt.id.as_str())
            || ops
                .iter()
                .any(|op| op["op"] != "OPEN" && op["debt"] == q["debt"]));
    if !closed {
        return;
    }
    let text = |v: &Value| v.as_str().map(core);
    let same: Vec<_> = ops
        .iter()
        .enumerate()
        .filter(|(_, op)| {
            op["op"] == "OPEN"
                && op["branch"] == q["branch"]
                && text(&op["question"]) == text(&q["text"])
        })
        .collect();
    let (rule, debt) = match same.as_slice() {
        [(i, _)] => ("question_debt_rebound", json!(format!("debt:{i}"))),
        _ => ("question_debt_closed", Value::Null),
    };
    out.value["next_question"]["debt"] = debt;
    out.note(rule, "/next_question/debt".into());
}

/// The whole message only asks for a summary or to go on: that is no lack of progress.
const REQUESTS: [&str; 24] = [
    "摘要",
    "請摘要",
    "幫我摘要",
    "请摘要",
    "帮我摘要",
    "總結",
    "請總結",
    "幫我總結",
    "总结",
    "请总结",
    "帮我总结",
    "繼續",
    "繼續聊",
    "想繼續",
    "想繼續聊",
    "我想繼續",
    "我想繼續聊",
    "继续",
    "继续聊",
    "想继续",
    "想继续聊",
    "summary",
    "continue",
    "go on",
];
/// The whole message says only that the student does not know: that answers no case.
const UNKNOWN: [&str; 10] = [
    "我不知道",
    "不知道",
    "我不清楚",
    "不清楚",
    "我不知道耶",
    "不知道耶",
    "i don't know",
    "i dont know",
    "no sé",
    "no lo sé",
];

/// Returns whether events were removed.
fn message_without_a_view(out: &mut Normalized, student: &str, ledger: &Registry) -> bool {
    if !ledger.parameters.guidance {
        return false;
    }
    let said = core(student).to_lowercase();
    if REQUESTS.contains(&said.as_str())
        && list(&out.value, "events").is_empty()
        && out.value["student_added"] == "nothing_new"
    {
        out.value["student_added"] = json!("other");
        out.note("request_is_no_answer", "/student_added".into());
    }
    if !UNKNOWN.contains(&said.as_str()) {
        return false;
    }
    // A line opened with these words has no claim to stand on; that is left to validation.
    if list(&out.value, "events").is_empty() || !list(&out.value, "branch_operations").is_empty() {
        return false;
    }
    // A debt opened or closed this turn has only these words to rest on.
    for i in (0..list(&out.value, "debt_operations").len()).rev() {
        remove_debt(&mut out.value, i);
    }
    out.value["events"] = json!([]);
    out.value["student_added"] = json!("nothing_new");
    out.note("unknown_is_no_answer", "/events".into());
    true
}

/// With no pending question there is nothing to answer. If the ledger already holds the same
/// fact, the event adds nothing and only its kind is wrong. A new fact is left to validation,
/// and so is an event that a debt operation may rely on.
fn restated_answer(out: &mut Normalized, ledger: &Registry) -> bool {
    let debts = list(&out.value, "debt_operations");
    if ledger.pending_question.is_some() || debts.iter().any(|op| op["op"] == "RESOLVE") {
        return false;
    }
    let mut removed = false;
    let mut original = 0;
    let mut i = 0;
    while let Some(event) = list(&out.value, "events").get(i) {
        let answers =
            event["kind"] == "COUNTEREXAMPLE_ANSWERED" || event["kind"] == "BOUNDARY_CONFIRMED";
        let known = stored_reference(&out.value, ledger, i)
            .is_some_and(|reference| !reference.starts_with("event:"));
        let reference = json!(format!("event:{i}"));
        let used = list(&out.value, "debt_operations")
            .iter()
            .any(|op| op["source_event"] == reference);
        if answers && known && !used {
            if let Some(events) = out.value["events"].as_array_mut() {
                events.remove(i);
            }
            shift_references(&mut out.value, "event:", i);
            out.note(
                "restated_answer_without_question",
                format!("/events/{original}"),
            );
            removed = true;
        } else {
            i += 1;
        }
        original += 1;
    }
    removed
}

fn is_critical(op: &Value) -> bool {
    op["critical"] != false || op["kind"] == "CORE_CONTRADICTION"
}

fn remove_debt(b: &mut Value, i: usize) {
    if let Some(ops) = b["debt_operations"].as_array_mut() {
        ops.remove(i);
    }
    if let Some(slot) = b.pointer_mut("/next_question/debt")
        && index(slot, "debt:") == Some(i)
    {
        *slot = Value::Null;
    }
    shift_references(b, "debt:", i);
}

/// OPEN.source_event pointing at an event that does not exist. A reference to a real event on
/// another line is a different mistake (the line may be wrong) and is left to validation.
fn source_events(out: &mut Normalized, ledger: &Registry) {
    let mut i = 0;
    let mut original = 0;
    while i < list(&out.value, "debt_operations").len() {
        let step = source_event(&out.value, ledger, i);
        let path = format!("/debt_operations/{original}");
        original += 1;
        match step {
            Source::Keep => {}
            Source::Bind(reference) => {
                out.value["debt_operations"][i]["source_event"] = json!(reference);
                out.note("source_event_rebound", format!("{path}/source_event"));
            }
            Source::Omit => {
                remove_debt(&mut out.value, i);
                out.note("debt_without_source", path);
                continue;
            }
        }
        i += 1;
    }
}

enum Source {
    Keep,
    Bind(String),
    Omit,
}

fn source_event(b: &Value, ledger: &Registry, i: usize) -> Source {
    let op = &b["debt_operations"][i];
    let (Some(branch), Some(reference)) = (op["branch"].as_str(), op["source_event"].as_str())
    else {
        return Source::Keep;
    };
    if op["op"] != "OPEN" {
        return Source::Keep;
    }
    if let Some(n) = index(&op["source_event"], "event:")
        && list(b, "events").get(n).is_some()
    {
        return match stored_reference(b, ledger, n) {
            Some(stored) if stored != reference => Source::Bind(stored),
            _ => Source::Keep,
        };
    }
    if ledger.events.iter().any(|e| e.id == reference && e.active) {
        return Source::Keep;
    }
    let here: Vec<(usize, &Value)> = list(b, "events")
        .iter()
        .enumerate()
        .filter(|(_, e)| e["branch"] == branch)
        .collect();
    let quoted: Vec<_> = here
        .iter()
        .filter(|(_, e)| e["evidence"].is_string() && e["evidence"] == op["evidence"])
        .collect();
    // Only the same quote identifies the source. Being the only new event on the line does not:
    // the question may be about an older one.
    if let [(n, _)] = quoted.as_slice()
        && let Some(stored) = stored_reference(b, ledger, *n)
    {
        return Source::Bind(stored);
    }
    // "event:N" names an event of this turn. A turn without events has none, and a question about
    // nothing the student just said is not worth the turn.
    let absent = list(b, "events").is_empty() && index(&op["source_event"], "event:").is_some();
    // Nothing on this line could ever be the source, so no other reference would be valid
    // either. Merging lines moves events between them: leave that to validation.
    let impossible = here.is_empty()
        && !ledger.events.iter().any(|e| e.active && e.branch == branch)
        && !list(b, "branch_operations")
            .iter()
            .any(|op| op["op"] == "MERGE");
    if (absent || impossible) && !is_critical(op) {
        Source::Omit
    } else {
        Source::Keep
    }
}

/// Taking back an event twice, or one that is already inactive, changes nothing. Nor does taking
/// back a fact that this same batch states again: it would only be scored a second time. A
/// reference that does not exist may stand for a real event, so it stays and validation
/// rejects it. A REVISE that changes neither the claim nor an event is an UPDATE.
fn invalidated_events(out: &mut Normalized, ledger: &Registry) {
    for i in 0..list(&out.value, "branch_operations").len() {
        let events = list(&out.value, "events").to_vec();
        let op = &mut out.value["branch_operations"][i];
        let Some(ids) = op
            .get_mut("invalidate_events")
            .and_then(Value::as_array_mut)
        else {
            continue;
        };
        let before = ids.len();
        let mut seen = Vec::new();
        ids.retain(|v| {
            let known = ledger.events.iter().find(|e| *v == e.id.as_str());
            let pointless = known.is_some_and(|known| {
                !known.active
                    || events
                        .iter()
                        .any(|e| same_fact(e, &known.branch, &known.proposition))
            });
            let keep = !v.is_string() || (!pointless && !seen.contains(v));
            seen.push(v.clone());
            keep
        });
        let (shorter, empty) = (ids.len() != before, ids.is_empty());
        if shorter {
            let path = format!("/branch_operations/{i}/invalidate_events");
            out.note("invalidated_event_redundant", path);
        }
        let op = &mut out.value["branch_operations"][i];
        let same_claim = ledger.branches.iter().any(|b| {
            op["branch"] == b.id.as_str()
                && op["proposition"]
                    .as_str()
                    .is_some_and(|p| key(p) == key(&b.proposition))
        });
        if op["op"] == "REVISE" && empty && same_claim {
            op["op"] = json!("UPDATE");
            if let Some(fields) = op.as_object_mut() {
                fields.remove("invalidate_events");
            }
            out.note(
                "revise_without_change",
                format!("/branch_operations/{i}/op"),
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        argument_registry::TurnEvidence,
        exploration_store::{LOCAL_PROMPT_VERSION, parse_batch},
    };
    use uuid::Uuid;

    fn context(text: &str) -> Context {
        let mut registry = Registry::new(Default::default()).unwrap();
        registry.local_autonomy = true;
        Context {
            prompt_version: LOCAL_PROMPT_VERSION.into(),
            registry,
            student_id: Uuid::new_v4(),
            student_text: text.into(),
            previous_question_heard: true,
            prompts: crate::exploration_socratic::prompts::Prompts::built_in(),
        }
    }

    /// The outcome of validating `b` as it is.
    fn validate(c: &Context, b: &Value, reply: &str) -> Result<Registry, &'static str> {
        let mut next = c.registry.clone();
        let batch = parse_batch(c, b)?;
        next.apply(
            &batch,
            TurnEvidence {
                student_id: c.student_id,
                student_text: &c.student_text,
                reply_text: reply,
                previous_question_heard: true,
            },
        )?;
        Ok(next)
    }

    fn claim(quote: &str) -> Value {
        json!({"schema_version":SCHEMA_VERSION,"relation":"related",
            "branch_operations":[{"op":"ADD","reference":"NEW1","proposition":"會檢舉","label":"檢舉",
                "evidence":quote,"supersedes":null}],
            "events":[{"branch":"NEW1","kind":"CORE_CLAIM","proposition":"會檢舉","evidence":quote,
                "previous_question_id":null}],
            "debt_operations":[],"progress_class":"NEW_CORE_OR_MAJOR_BREAKTHROUGH","engagement":"answer",
            "next_question":null,"current_topic_status":"open","wrapup_intent":"none",
            "major_change":false,"context_incomplete":false})
    }

    fn open(source: &str) -> Value {
        json!({"op":"OPEN","branch":"NEW1","kind":"REASON_MISSING","question":"為什麼？",
            "evidence":"會檢舉","source_event":source,"critical":false})
    }

    fn rules(n: &Normalized) -> Vec<&str> {
        n.changes
            .iter()
            .filter_map(|c| c["rule"].as_str())
            .collect()
    }

    /// A ledger with one line (B1) and one event (E1), and a pending question.
    fn second_turn(question: &str, answer: &str) -> Context {
        let mut c = context("會檢舉");
        let mut b = claim("會檢舉");
        b["next_question"] = json!({"text":question,"branch":"NEW1","debt":null,"opens_topic":false,"pending_label":null});
        c.registry = validate(&c, &b, question).unwrap();
        c.student_id = Uuid::new_v4();
        c.student_text = answer.into();
        c
    }

    fn reason(quote: &str) -> Value {
        let mut b = claim(quote);
        b["branch_operations"] = json!([]);
        b["events"][0]["branch"] = json!("B1");
        b["events"][0]["kind"] = json!("NEW_REASON");
        b["events"][0]["proposition"] = json!("理由");
        b["progress_class"] = json!("NEW_REASON");
        b
    }

    #[test]
    fn a_valid_batch_is_unchanged() {
        let c = context("會檢舉");
        let mut b = claim("會檢舉");
        b["debt_operations"] = json!([open("event:0")]);
        b["next_question"] = json!({"text":"為什麼？","branch":"NEW1","debt":"debt:0","opens_topic":false,"pending_label":null});
        let n = normalize(&b, &c);
        assert_eq!(n.value, b);
        assert!(n.changes.is_empty());
        assert!(validate(&c, &n.value, "為什麼？").is_ok());
    }

    #[test]
    fn a_question_missing_from_the_reply_is_not_dropped_here() {
        let c = context("會檢舉");
        let mut b = claim("會檢舉");
        b["debt_operations"] = json!([open("event:0")]);
        b["next_question"] = json!({"text":"為什麼？","branch":"NEW1","debt":"debt:0","opens_topic":false,"pending_label":null});
        for reply in ["你的立場是會檢舉。", "換成是你的好朋友，談談你的理由。"]
        {
            let n = normalize(&b, &c);
            assert!(n.changes.is_empty());
            assert_eq!(
                validate(&c, &n.value, reply),
                Err("question_reply_mismatch")
            );
        }
    }

    #[test]
    fn evidence_is_copied_from_the_student() {
        let c = context("我覺得「公平」很重要，所以會檢舉。");
        let mut b = claim("公平 很重要,所以會檢舉");
        b["events"][0]["evidence"] = json!("\"公平\"很重要,所以會檢舉!");
        assert_eq!(validate(&c, &b, "好。"), Err("invalid_evidence"));
        let n = normalize(&b, &c);
        assert_eq!(n.value["events"][0]["evidence"], "公平」很重要，所以會檢舉");
        // Missing quotation marks are different text: still rejected, never guessed.
        assert_eq!(rules(&n), ["evidence_punctuation"]);
        assert_eq!(validate(&c, &n.value, "好。"), Err("invalid_evidence"));
        b["branch_operations"][0]["evidence"] = json!("很重要, 所以會檢舉");
        assert!(validate(&c, &normalize(&b, &c).value, "好。").is_ok());
    }

    /// Whether the borrowed words fit the answer is a question of meaning.
    #[test]
    fn words_borrowed_from_the_question_are_noticed_but_not_removed() {
        for (question, quote) in [
            ("換作是朋友，你會檢舉嗎？", "會檢舉"),
            ("換作是朋友，你會檢舉嗎？", "我會檢舉。"),
            ("如果選擇沉默能保護朋友，你會檢舉嗎？", "會選擇沉默"),
        ] {
            let c = second_turn(question, "會。");
            assert!(borrowed_words(&c.student_text, quote, Some(question)).is_some());
            assert!(normalize(&reason(quote), &c).changes.is_empty());
        }
    }

    #[test]
    fn evidence_never_reverses_an_answer() {
        for (question, answer, quote) in [
            ("你會不會檢舉？", "會", "不會檢舉"),
            ("你會不會檢舉？", "不會", "會檢舉"),
            ("你會檢舉嗎？", "會", "會告訴老師"),
            ("Would you nobody?", "no", "nobody"),
            // The borrowed words reverse the answer, or pick one of the options for the student.
            ("如果不檢舉會害到別人，你會檢舉嗎？", "會。", "會不檢舉"),
            (
                "If not reporting hurts them, would you report?",
                "I would",
                "I would not report",
            ),
            ("你看結果還是看規則？", "看", "看規則"),
            (
                "你會檢舉嗎？",
                "我覺得這要看情況，因為每個人不一樣",
                "會檢舉",
            ),
        ] {
            let c = second_turn(question, answer);
            let n = normalize(&reason(quote), &c);
            assert!(n.changes.is_empty(), "{answer} / {quote}");
        }
        assert_eq!(same_words("我不會，檢舉", "會,檢舉"), None);
        assert_eq!(same_words("好，好", "好,"), None);
        assert_eq!(same_words("nobody, really", "body,really"), None);
    }

    #[test]
    fn one_short_quote_is_credited_once() {
        let c = second_turn("你會檢舉嗎？", "會");
        let mut b = reason("會");
        b["events"] = json!([
            {"branch":"B1","kind":"PREMISE_CLARIFIED","proposition":"甲","evidence":"會","previous_question_id":null},
            {"branch":"B1","kind":"PREMISE_CLARIFIED","proposition":" 甲","evidence":"會","previous_question_id":null}]);
        assert_eq!(validate(&c, &b, "好。"), Err("duplicate_evidence"));
        let n = normalize(&b, &c);
        assert_eq!(rules(&n), ["event_same_quote"]);
        assert_eq!(n.changes[0]["path"], "/events/1");
        assert_eq!(n.value["progress_class"], "IMPORTANT_CLARIFICATION");
        assert!(validate(&c, &n.value, "好。").is_ok());
        // Two different facts, or two kinds of the same one: the order must not decide.
        for (field, other) in [("proposition", "乙"), ("kind", "NEW_REASON")] {
            let mut two = b.clone();
            two["events"][1][field] = json!(other);
            for _ in 0..2 {
                assert!(normalize(&two, &c).changes.is_empty(), "{field}");
                two["events"].as_array_mut().unwrap().reverse();
            }
        }
        // Another line, or an operation that may need either event: not decided here.
        b["events"][1]["branch"] = json!("NEW1");
        assert!(normalize(&b, &c).changes.is_empty());
        b["events"][1]["branch"] = json!("B1");
        b["debt_operations"] = json!([{"op":"RESOLVE","debt":"D1","evidence":"會"}]);
        assert!(normalize(&b, &c).changes.is_empty());
    }

    #[test]
    fn missing_source_event_is_bound_when_only_one_fits() {
        let c = context("會檢舉");
        for source in ["event:7", "E9"] {
            let mut b = claim("會檢舉");
            b["debt_operations"] = json!([open(source)]);
            assert_eq!(validate(&c, &b, "好。"), Err("unknown_source_event"));
            let n = normalize(&b, &c);
            assert_eq!(n.value["debt_operations"][0]["source_event"], "event:0");
            assert_eq!(validate(&c, &n.value, "好。").unwrap().debts.len(), 1);
        }
    }

    #[test]
    fn a_question_about_an_older_event_is_not_bound_to_the_new_one() {
        let c = second_turn("為什麼？", "不小心可以免責，沒阻止也算");
        let mut b = reason("不小心可以免責");
        b["debt_operations"] = json!([open("E9")]);
        b["debt_operations"][0]["branch"] = json!("B1");
        b["debt_operations"][0]["evidence"] = json!("沒阻止也算");
        assert!(normalize(&b, &c).changes.is_empty());
    }

    #[test]
    fn restated_fact_uses_the_reference_it_already_has() {
        let c = second_turn("為什麼？", "會檢舉");
        let mut b = reason("會檢舉");
        b["events"][0]["proposition"] = json!("會檢舉");
        b["progress_class"] = json!("NO_PROGRESS");
        b["debt_operations"] = json!([open("event:0")]);
        b["debt_operations"][0]["branch"] = json!("B1");
        assert_eq!(validate(&c, &b, "好。"), Err("unknown_source_event"));
        let n = normalize(&b, &c);
        assert_eq!(n.value["debt_operations"][0]["source_event"], "E1");
        assert!(validate(&c, &n.value, "好。").is_ok());
        b.as_object_mut().unwrap().remove("progress_class");
        assert_eq!(normalize(&b, &c).value["progress_class"], "NO_PROGRESS");
    }

    #[test]
    fn a_source_is_never_guessed() {
        let c = context("會檢舉，因為公平");
        let mut b = claim("會檢舉");
        b["events"]
            .as_array_mut()
            .unwrap()
            .push(json!({"branch":"NEW1","kind":"NEW_REASON",
            "proposition":"公平","evidence":"因為公平","previous_question_id":null}));
        b["debt_operations"] = json!([open("event:9")]);
        b["debt_operations"][0]["evidence"] = json!("檢舉");
        assert!(normalize(&b, &c).changes.is_empty(), "two candidates");
        b["debt_operations"][0]["evidence"] = json!("因為公平");
        let n = normalize(&b, &c);
        assert_eq!(n.value["debt_operations"][0]["source_event"], "event:1");
        // A real event on another line is a different mistake.
        b["debt_operations"][0]["source_event"] = json!("event:0");
        b["debt_operations"][0]["branch"] = json!("NEW2");
        assert!(normalize(&b, &c).changes.is_empty(), "wrong line");
    }

    #[test]
    fn a_debt_that_can_have_no_source_is_omitted() {
        let c = context("嗯");
        let mut b = claim("嗯");
        b["branch_operations"] = json!([]);
        b["events"] = json!([]);
        b["debt_operations"] =
            json!([open("event:0"), {"op":"WITHDRAW","debt":"D1","evidence":"嗯"}]);
        b["next_question"] = json!({"text":"為什麼？","debt":"debt:0"});
        let n = normalize(&b, &c);
        assert_eq!(rules(&n), ["debt_without_source"]);
        assert_eq!(list(&n.value, "debt_operations").len(), 1);
        assert!(n.value["next_question"]["debt"].is_null());
        assert_eq!(n.value["next_question"]["text"], "為什麼？");
        b["debt_operations"][0]["kind"] = json!("CORE_CONTRADICTION");
        assert!(normalize(&b, &c).changes.is_empty());
        // The line has older facts, but "event:0" names one of this turn, and there is none.
        let c = second_turn("你最看重哪一點？", "對");
        b["debt_operations"] = json!([open("event:0")]);
        b["debt_operations"][0]["branch"] = json!("B1");
        b["debt_operations"][0]["evidence"] = json!("對");
        assert_eq!(rules(&normalize(&b, &c)), ["debt_without_source"]);
    }

    #[test]
    fn invalidating_nothing_is_not_an_error() {
        let c = second_turn("為什麼？", "改成不檢舉");
        let mut b = claim("改成不檢舉");
        b["branch_operations"] = json!([{"op":"REVISE","branch":"B1","proposition":"不檢舉","label":"檢舉",
            "evidence":"改成不檢舉","invalidate_events":["E1","E1","E8"]}]);
        b["events"][0]["branch"] = json!("B1");
        b["events"][0]["proposition"] = json!("不檢舉");
        assert!(validate(&c, &b, "好。").is_err());
        let n = normalize(&b, &c);
        assert_eq!(
            n.value["branch_operations"][0]["invalidate_events"],
            json!(["E1", "E8"])
        );
        let r = validate(&c, &n.value, "好。");
        assert_eq!(r, Err("unknown_event"), "E8 may stand for a real event");
        b["branch_operations"][0]["invalidate_events"] = json!(["E1", "E1"]);
        let mut r = validate(&c, &normalize(&b, &c).value, "好。").unwrap();
        assert_eq!(r.events.iter().filter(|e| e.active).count(), 1);
        // Already inactive: nothing left to take back.
        r.pending_question = None;
        let mut later = c;
        later.registry = r;
        later.student_id = Uuid::new_v4();
        b["branch_operations"][0]["invalidate_events"] = json!(["E1"]);
        let n = normalize(&b, &later);
        assert_eq!(n.value["branch_operations"][0]["op"], "UPDATE");
    }

    /// The pending question waits on D1 (PREMISE_UNCONFIRMED), opened on B1.
    fn asked_about_a_premise(answer: &str) -> Context {
        let mut c = context("會檢舉");
        let mut b = claim("會檢舉");
        b["debt_operations"] = json!([open("event:0")]);
        b["debt_operations"][0]["kind"] = json!("PREMISE_UNCONFIRMED");
        b["next_question"] = json!({"text":"看結果還是看規則？","branch":"NEW1","debt":"debt:0",
            "opens_topic":false,"pending_label":null});
        c.registry = validate(&c, &b, "看結果還是看規則？").unwrap();
        c.student_id = Uuid::new_v4();
        c.student_text = answer.into();
        c
    }

    #[test]
    fn the_next_question_waits_on_the_debt_opened_for_it() {
        let c = asked_about_a_premise("看規則");
        let mut b = reason("看規則");
        b["events"][0]["kind"] = json!("PREMISE_CLARIFIED");
        b["progress_class"] = json!("IMPORTANT_CLARIFICATION");
        let mut opened = open("event:0");
        opened["branch"] = json!("B1");
        opened["evidence"] = json!("看規則");
        opened["question"] = json!("規則錯了呢?");
        b["debt_operations"] = json!([{"op":"RESOLVE","debt":"D1","evidence":"看規則"}, opened]);
        b["next_question"] = json!({"text":"規則錯了呢？","branch":"B1","debt":"D1",
            "opens_topic":false,"pending_label":null});
        let n = normalize(&b, &c);
        assert_eq!(n.value["next_question"]["debt"], "debt:1");
        let r = validate(&c, &n.value, "規則錯了呢？").unwrap();
        assert_eq!(
            r.pending_question.unwrap().debt,
            Some(r.debts[1].id.clone())
        );
        // Another question was opened: only the link is dropped, never the answer.
        b["debt_operations"][1]["question"] = json!("朋友呢？");
        let n = normalize(&b, &c);
        assert_eq!(rules(&n), ["question_debt_closed"]);
        assert!(validate(&c, &n.value, "規則錯了呢？").is_ok());
        // Nothing was opened: an ordinary follow-up.
        b["debt_operations"].as_array_mut().unwrap().pop();
        let n = normalize(&b, &c);
        assert_eq!(rules(&n), ["question_debt_closed"]);
        assert!(n.value["next_question"]["debt"].is_null());
    }

    /// Seen on 2026-12-29: the answer 「算」 was thrown away because the next question was still
    /// linked to the debt that the answer itself settled.
    #[test]
    fn an_answer_is_kept_when_the_next_question_names_the_debt_it_settles() {
        let mut c = asked_about_a_premise("看規則");
        c.registry.parameters.settle_answered = true;
        let mut b = reason("看規則");
        b["next_question"] = json!({"text":"規則錯了呢？","branch":"B1","debt":"D1",
            "opens_topic":false,"pending_label":null});
        assert_eq!(
            validate(&c, &b, "規則錯了呢？").err(),
            Some("unknown_target_debt")
        );
        let n = normalize(&b, &c);
        assert_eq!(rules(&n), ["question_debt_closed"]);
        let r = validate(&c, &n.value, "規則錯了呢？").unwrap();
        assert_eq!(r.debts[0].status, "resolved");
        assert_eq!(r.pending_question.unwrap().debt, None);
        // Nothing was answered: the question may go on waiting for the same debt.
        b["events"] = json!([]);
        b["progress_class"] = json!("NO_PROGRESS");
        let n = normalize(&b, &c);
        assert_eq!(n.value["next_question"]["debt"], "D1");
    }

    /// Seen four times on 2026-12-29: the statement was thrown away with the wrong RESOLVE.
    #[test]
    fn a_statement_is_kept_when_an_older_case_is_resolved_with_it() {
        let mut c = asked_about_a_premise("看規則");
        c.registry.debts[0].kind = DebtType::CounterexampleUnanswered;
        let mut b = reason("看規則");
        b["debt_operations"] = json!([
            {"op":"RESOLVE","debt":"D1","evidence":"看規則","supporting_event":null,"resolution_reason":null},
            open("event:0")
        ]);
        b["debt_operations"][1]["branch"] = json!("B1");
        b["debt_operations"][1]["evidence"] = json!("看規則");
        b["debt_operations"][1]["question"] = json!("規則錯了呢？");
        b["next_question"] = json!({"text":"規則錯了呢？","branch":"B1","debt":"debt:1",
            "opens_topic":false,"pending_label":null});
        let mut answered = b.clone();
        answered["events"][0]["kind"] = json!("COUNTEREXAMPLE_ANSWERED");
        assert!(
            normalize(&answered, &c).changes.is_empty(),
            "it was just asked"
        );
        c.registry.pending_question.as_mut().unwrap().debt = None;
        assert_eq!(
            validate(&c, &b, "規則錯了呢？").err(),
            Some("debt_question_mismatch")
        );
        let n = normalize(&b, &c);
        assert_eq!(rules(&n), ["resolved_without_an_answer"]);
        assert_eq!(n.value["next_question"]["debt"], "debt:0");
        let r = validate(&c, &n.value, "規則錯了呢？").unwrap();
        assert_eq!(r.debts[0].status, "open");
        assert_eq!(r.events.len(), 2);
        assert_eq!(
            r.pending_question.unwrap().debt,
            Some(r.debts[1].id.clone())
        );
    }

    #[test]
    fn a_complaint_about_the_question_stops_the_ledger_waiting_for_it() {
        let mut c = asked_about_a_premise("前面問過了");
        let mut b = reason("前面問過了");
        b["events"] = json!([]);
        b["progress_class"] = json!("NO_PROGRESS");
        b["engagement"] = json!("continue");
        b["student_added"] = json!("already_asked");
        assert!(normalize(&b, &c).changes.is_empty(), "only with guidance");
        c.registry.parameters.guidance = true;
        let n = normalize(&b, &c);
        assert_eq!(rules(&n), ["complaint_withdraws_question"]);
        let r = validate(&c, &n.value, "換個角度。").unwrap();
        assert_eq!(r.debts[0].status, "withdrawn");
        for (field, value) in [
            ("student_added", "did_not_understand"),
            // 2026-12-29 實測：堅持「不可能」和嫌語氣都不是說這題問過了
            ("student_added", "nothing_new"),
            ("student_added", "complaint"),
            ("engagement", "refusal"),
        ] {
            let mut other = b.clone();
            other[field] = json!(value);
            assert!(normalize(&other, &c).changes.is_empty(), "{value}");
        }
    }

    /// 需求方 2026-12-29 試 G6.9.2：「我不知道」被記成答過案例，「摘要」與「想繼續聊」算成停滯。
    #[test]
    fn a_message_without_a_view_neither_answers_nor_stalls() {
        let mut c = asked_about_a_premise("我不知道。");
        c.registry.parameters.guidance = true;
        let mut b = reason("我不知道");
        b["events"][0]["kind"] = json!("COUNTEREXAMPLE_ANSWERED");
        b["student_added"] = json!("nothing_new");
        // 模型順手結清這一題、又為下一題開一筆，都只靠「我不知道」（2026-12-29 試 G6.10.0）
        let mut next = open("event:0");
        next["branch"] = json!("B1");
        next["evidence"] = json!("我不知道");
        b["debt_operations"] = json!([{"op":"RESOLVE","debt":"D1","evidence":"我不知道"}, next]);
        b["next_question"] = json!({"text":"換個角度？","branch":"B1","debt":"debt:1",
            "opens_topic":false,"pending_label":null});
        let n = normalize(&b, &c);
        assert_eq!(n.value["events"], json!([]));
        assert_eq!(n.value["progress_class"], "NO_PROGRESS");
        assert_eq!(n.value["debt_operations"], json!([]));
        let r = validate(&c, &n.value, "換個角度？").unwrap();
        assert_eq!((r.debts.len(), r.debts[0].status.as_str()), (1, "open"));

        b["debt_operations"] = json!([]);
        b["next_question"] = Value::Null;
        c.student_text = "我不知道，可能要看規則".into();
        assert_eq!(normalize(&b, &c).value["events"], b["events"]);

        b["events"] = json!([]);
        b["progress_class"] = json!("NO_PROGRESS");
        for (said, added) in [
            ("摘要", "other"),
            ("想繼續聊！", "other"),
            ("摘要。我覺得還是要看規則", "nothing_new"),
        ] {
            c.student_text = said.into();
            assert_eq!(normalize(&b, &c).value["student_added"], added, "{said}");
        }
    }

    #[test]
    fn removing_an_event_never_redirects_a_reference_to_it() {
        let mut c = second_turn("為什麼？", "對，我會檢舉，因為公平");
        c.registry.pending_question = None;
        let mut b = reason("因為公平");
        let mut restated = b["events"][0].clone();
        restated["kind"] = json!("BOUNDARY_CONFIRMED");
        restated["proposition"] = json!("會檢舉");
        restated["evidence"] = json!("我會檢舉");
        b["events"].as_array_mut().unwrap().insert(0, restated);
        b["debt_operations"] = json!([{"op":"RESOLVE","debt":"D1","evidence":"我會檢舉",
            "supporting_event":"event:0","resolution_reason":"確認"}]);
        let n = normalize(&b, &c);
        assert_eq!(list(&n.value, "events").len(), 2);
        assert_eq!(validate(&c, &n.value, "好。"), Err("unasked_question"));
    }

    #[test]
    fn restating_a_claim_is_not_a_revision() {
        let c = second_turn("真的嗎？", "我還是會檢舉");
        let mut b = claim("會檢舉");
        b["branch_operations"] = json!([{"op":"REVISE","branch":"B1","proposition":"會檢舉","label":"檢舉",
            "evidence":"還是會檢舉","invalidate_events":["E1"]}]);
        b["events"][0]["branch"] = json!("B1");
        b.as_object_mut().unwrap().remove("progress_class");
        let n = normalize(&b, &c);
        assert_eq!(n.value["progress_class"], "NO_PROGRESS");
        let r = validate(&c, &n.value, "好。").unwrap();
        assert_eq!(r.events, c.registry.events);
        assert_eq!(r.branches[0].revised_at, c.registry.branches[0].revised_at);
        assert_eq!(r.earned_weight, c.registry.earned_weight);
    }

    #[test]
    fn a_full_stop_does_not_make_a_second_quote() {
        let c = second_turn("為什麼？", "因為公平。");
        let mut b = reason("因為公平");
        let mut other = b["events"][0].clone();
        other["proposition"] = json!("公平是標準");
        other["evidence"] = json!("因為公平。");
        b["events"].as_array_mut().unwrap().push(other);
        let n = normalize(&b, &c);
        assert_eq!(validate(&c, &n.value, "好。"), Err("duplicate_evidence"));
    }

    #[test]
    fn agreeing_without_a_question_adds_nothing_but_keeps_the_next_question() {
        let mut c = second_turn("為什麼？", "對");
        c.registry.pending_question = None;
        let mut b = reason("對");
        b["events"][0]["kind"] = json!("BOUNDARY_CONFIRMED");
        b["events"][0]["proposition"] = json!("會檢舉");
        b["progress_class"] = json!("IMPORTANT_CLARIFICATION");
        b["debt_operations"] = json!([open("event:0")]);
        b["debt_operations"][0]["branch"] = json!("B1");
        b["debt_operations"][0]["evidence"] = json!("對");
        b["next_question"] = json!({"text":"朋友呢？","branch":"B1","debt":"debt:0",
            "opens_topic":false,"pending_label":null});
        assert_eq!(
            validate(&c, &b, "朋友呢？").unwrap_err(),
            "unasked_question"
        );
        let n = normalize(&b, &c);
        assert_eq!(n.value["progress_class"], "NO_PROGRESS");
        let r = validate(&c, &n.value, "朋友呢？").unwrap();
        assert_eq!((r.events.len(), r.debts.len()), (1, 1));
        assert_eq!(r.pending_question.unwrap().text, "朋友呢？");
        // A fact the ledger does not hold must not disappear silently.
        b["events"][0]["proposition"] = json!("看情況");
        let n = normalize(&b, &c);
        assert_eq!(
            validate(&c, &n.value, "朋友呢？").unwrap_err(),
            "unasked_question"
        );
    }

    #[test]
    fn a_line_that_only_repeats_a_reason_does_not_cost_the_turn() {
        let c = context("說謊就是不對，因為會破壞信任");
        let mut b = claim("說謊就是不對");
        b["events"]
            .as_array_mut()
            .unwrap()
            .push(json!({"branch":"NEW1","kind":"NEW_REASON",
            "proposition":"會破壞信任","evidence":"因為會破壞信任","previous_question_id":null}));
        b["branch_operations"].as_array_mut().unwrap().push(json!({"op":"ADD","reference":"NEW2",
            "proposition":"會破壞信任","label":"理由","evidence":"因為會破壞信任","supersedes":null}));
        assert_eq!(
            validate(&c, &b, "好。"),
            Err("branch_without_student_claim")
        );
        let n = normalize(&b, &c);
        assert_eq!(rules(&n), ["line_repeats_event"]);
        let r = validate(&c, &n.value, "好。").unwrap();
        assert_eq!((r.branches.len(), r.events.len()), (1, 2));
        // It says something of its own, or something else refers to it: not decided here.
        let mut own = b.clone();
        own["branch_operations"][1]["proposition"] = json!("信任最重要");
        assert!(normalize(&own, &c).changes.is_empty());
        b["next_question"] = json!({"text":"為什麼？","branch":"NEW2","debt":null});
        assert!(normalize(&b, &c).changes.is_empty());
    }

    /// The student only adds an exception. Whatever operation the live reply picks, nothing the
    /// ledger already holds may change before the turn is recorded with the claims in view.
    #[test]
    fn no_operation_retires_a_claim_unseen() {
        use super::super::{Origin, apply};
        let mut c = context("說謊不對，信任最重要");
        let mut b = claim("說謊不對");
        b["branch_operations"][0]["proposition"] = json!("說謊不對");
        b["events"][0]["proposition"] = json!("說謊不對");
        let mut second = b.clone();
        for group in ["branch_operations", "events"] {
            let mut item = second[group][0].take();
            item["proposition"] = json!("信任最重要");
            item["evidence"] = json!("信任最重要");
            let line = if group == "events" {
                "branch"
            } else {
                "reference"
            };
            item[line] = json!("NEW2");
            b[group].as_array_mut().unwrap().push(item);
        }
        c.registry = validate(&c, &b, "好。").unwrap();
        c.student_id = Uuid::new_v4();
        let quote = "善意的謊言沒關係";
        c.student_text = quote.into();
        let mut turn = reason(quote);
        turn["events"][0]["proposition"] = json!(quote);
        let ops = [
            json!({"op":"UPDATE","branch":"B1","proposition":quote,"label":"例外","evidence":quote}),
            json!({"op":"REVISE","branch":"B1","proposition":quote,"label":"例外","evidence":quote,"invalidate_events":[]}),
            json!({"op":"REVISE","branch":"B1","proposition":"說謊不對","label":"例外","evidence":quote,"invalidate_events":["E1"]}),
            json!({"op":"ADD","reference":"NEW1","proposition":quote,"label":"例外","evidence":quote,"supersedes":"B1"}),
            json!({"op":"RETRACT","branch":"B1","evidence":quote}),
            json!({"op":"MERGE","branch":"B1","into":"B2","evidence":quote}),
        ];
        for op in ops {
            let mut b = turn.clone();
            if op["op"] == "ADD" {
                b["events"][0]["branch"] = json!("NEW1");
                b["events"][0]["kind"] = json!("CORE_CLAIM");
            } else if op["op"] == "RETRACT" {
                b["events"][0]["branch"] = json!("B2");
            }
            b["branch_operations"] = json!([op]);
            let b = normalize(&b, &c).value;
            assert!(
                validate(&c, &b, "好。").is_ok(),
                "the plain rules allow {op}"
            );
            for origin in [Origin::Live, Origin::Patched] {
                let mut r = c.registry.clone();
                let batch = parse_batch(&c, &b).unwrap();
                let turn = TurnEvidence {
                    student_id: c.student_id,
                    student_text: &c.student_text,
                    reply_text: "好。",
                    previous_question_heard: true,
                };
                let result = apply(&mut r, &batch, turn, origin, true);
                assert_eq!(result.unwrap_err(), "claim_changed_without_view", "{op}");
                assert_eq!(r, c.registry);
            }
        }
    }

    /// A rebuild sees the claims, and still may not trade one for its exception.
    #[test]
    fn no_operation_retires_a_claim_without_the_words_for_it() {
        let quote = "被逼的就不用負責";
        let ops = [
            json!({"op":"UPDATE","branch":"B1"}),
            json!({"op":"REVISE","branch":"B1","invalidate_events":["E1","E2"]}),
            json!({"op":"RETRACT","branch":"B1"}),
            json!({"op":"MERGE","branch":"B1","into":"B2"}),
        ];
        for op in ops {
            let mut b = json!({"events":[{"branch":"B1","kind":"COUNTEREXAMPLE_ANSWERED",
                "evidence":quote,"proposition":quote}],"branch_operations":[op],"taken_back":quote});
            let (kept, changes) = keep_claims(&b, quote);
            assert_eq!(kept["branch_operations"], json!([]), "{op}");
            assert_eq!(kept["events"], b["events"]);
            assert_eq!(changes.len(), 1);
            assert!(kept.get("taken_back").is_none());
            b["events"][0]["kind"] = json!("CORE_CLAIM");
            b["taken_back"] = Value::Null;
            assert_eq!(keep_claims(&b, quote).0["branch_operations"], json!([]));
        }
        let mut b = json!({"events":[{"branch":"NEW1","kind":"CORE_CLAIM"}],"taken_back":null,
            "branch_operations":[{"op":"ADD","reference":"NEW1","supersedes":"B1"}]});
        let kept = keep_claims(&b, quote).0;
        assert_eq!(kept["branch_operations"][0]["op"], "ADD");
        assert!(kept["branch_operations"][0]["supersedes"].is_null());
        b["taken_back"] = json!(quote);
        assert_eq!(
            keep_claims(&b, quote).0["branch_operations"],
            b["branch_operations"]
        );
    }

    /// The more a student explains a change of mind, the more kinds of statements come with it.
    #[test]
    fn a_change_of_position_may_come_with_its_reason() {
        let quote = "我收回平分";
        let b = json!({"taken_back":quote,
            "events":[{"branch":"B1","kind":"CORE_CLAIM"},{"branch":"B1","kind":"NEW_REASON"}],
            "branch_operations":[{"op":"REVISE","branch":"B1","evidence":"應該按工作量分"}]});
        let (kept, changes) = keep_claims(&b, quote);
        assert_eq!(kept["branch_operations"], b["branch_operations"]);
        assert!(changes.is_empty());
        let mut only_a_reason = b.clone();
        only_a_reason["events"][0]["kind"] = json!("NEW_REASON");
        assert_eq!(
            keep_claims(&only_a_reason, quote).0["branch_operations"],
            json!([])
        );
    }

    #[test]
    fn the_same_words_never_take_back_two_claims() {
        let quote = "我收回平分，也收回要誠實";
        let mut b = json!({"taken_back":quote,"events":[],"branch_operations":[
            {"op":"RETRACT","branch":"B1","evidence":"我收回平分"},
            {"op":"RETRACT","branch":"B2","evidence":"我收回平分"}]});
        assert_eq!(keep_claims(&b, quote).0["branch_operations"], json!([]));
        b["branch_operations"][1]["evidence"] = json!("也收回要誠實");
        assert_eq!(
            keep_claims(&b, quote).0["branch_operations"],
            b["branch_operations"]
        );
    }

    #[test]
    fn a_reason_is_kept_when_it_does_not_settle_the_case_it_is_said_to() {
        let mut c = asked_about_a_premise("看規則");
        c.registry.debts[0].kind = DebtType::BoundaryUnclear;
        let mut b = reason("看規則");
        b["debt_operations"] = json!([{"op":"RESOLVE","debt":"D1","evidence":"看規則"}]);
        assert_eq!(
            validate(&c, &b, "好。").err(),
            Some("unsupported_debt_resolution")
        );
        let n = normalize(&b, &c);
        assert_eq!(rules(&n), ["resolved_without_an_answer"]);
        let r = validate(&c, &n.value, "好。").unwrap();
        assert_eq!((r.events.len(), r.debts[0].status.as_str()), (2, "open"));
    }

    #[test]
    fn a_bare_answer_is_told_from_a_short_statement() {
        for bare in ["可以", "不行。", "對阿", "不會吧", "後者", "No.", "Yes"] {
            assert!(is_bare_answer(bare), "{bare}");
        }
        for full in [
            "會檢舉",
            "不能說謊",
            "看規則",
            "公平",
            "No lies",
            "對朋友也會",
        ] {
            assert!(!is_bare_answer(full), "{full}");
        }
    }

    #[test]
    fn a_quote_without_its_negation_turns_the_view_around() {
        let lost = |student, quote| super::loses_negation(student, quote, "會告訴老師");
        assert!(lost("我不會告訴老師", "會告訴老師"));
        assert!(!lost("我會告訴老師", "會告訴老師"));
        assert!(!lost("我不會告訴老師", "不會告訴老師"));
        assert!(!lost("我會不會告訴老師要看情況", "會告訴老師"));
        assert!(!lost("我不是不會告訴老師", "會告訴老師"));
        assert!(!lost("本來不會告訴老師，後來會告訴老師", "會告訴老師"));
        assert!(!super::loses_negation(
            "我不會告訴老師",
            "會告訴老師",
            "不告訴老師"
        ));
        assert!(!lost("I would not tell", "tell"));
    }

    #[test]
    fn omitted_server_fields_are_filled() {
        let c = context("會檢舉");
        let mut b = claim("會檢舉");
        for field in ["schema_version", "progress_class", "major_change"] {
            b.as_object_mut().unwrap().remove(field);
        }
        b["events"][0]
            .as_object_mut()
            .unwrap()
            .remove("previous_question_id");
        assert_eq!(validate(&c, &b, "好。"), Err("invalid_schema"));
        let n = normalize(&b, &c);
        assert_eq!(n.value, claim("會檢舉"));
        assert!(n.changes.is_empty());
        assert_eq!(normalize(&json!([]), &c).value, json!([]));
    }
}
