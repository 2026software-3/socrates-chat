//! R3.11. Deterministic normalisation of one metadata batch, run before validation.
//!
//! Only facts Rust can check are used: the student's exact text, the delivered reply and
//! the ledger before this turn. Nothing here decides what the student meant. When more than
//! one correction is possible the batch is left alone, so validation (and, where allowed,
//! the model) still sees the original. The untouched input stays in `evaluations.batch` or
//! `jobs.original_batch`; `debug.normalization` lists which rule touched which field.
use super::patch::{fold_spans, folded};
use crate::{
    argument_registry::{Registry, key, supports_debt},
    dialogue_scoring::Progress,
    exploration_events::{EventType, SCHEMA_VERSION},
    exploration_references::LocalReferences,
    exploration_store::Context,
};
use serde_json::{Value, json};

/// Recorded with every managed evaluation so results before and after are never mixed.
pub(crate) const LEDGER_VERSION: &str = "R3.11";
/// A longer message is not a short answer: the model must quote part of it exactly.
const SHORT_ANSWER_CHARS: usize = 12;
const NEGATIONS: &str = "不沒没別别未無无非";
const LATIN_NEGATIONS: [&str; 9] = [
    "no", "not", "never", "none", "without", "cannot", "nunca", "sin", "nadie",
];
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

pub(crate) fn normalize(raw: &Value, c: &Context, reply: &str) -> Normalized {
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
    answer_on_its_own_line(&mut out, &ledger);
    undelivered_question(&mut out, reply);
    question_on_closed_debt(&mut out);
    source_events(&mut out, &ledger);
    let merged = restated_answer(&mut out, &ledger) || merged;
    invalidated_events(&mut out, &ledger);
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
    let question = c
        .registry
        .pending_question
        .as_ref()
        .map(|q| q.text.as_str());
    for group in ["branch_operations", "events", "debt_operations"] {
        for i in 0..list(&out.value, group).len() {
            let Some(quote) = out.value[group][i]["evidence"].as_str() else {
                continue;
            };
            if c.student_text.contains(quote) {
                continue;
            }
            let (rule, exact) = if let Some(exact) = same_words(&c.student_text, quote) {
                ("evidence_punctuation", exact)
            } else if let Some(exact) = without_question_words(&c.student_text, quote, question) {
                ("evidence_short_answer", exact)
            } else {
                continue;
            };
            out.value[group][i]["evidence"] = json!(exact);
            out.note(rule, format!("/{group}/{i}/evidence"));
        }
    }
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

/// "會" quoted as "我會檢舉": the whole short answer followed only by words of the question it
/// answers. The answer must come first, so an added "不" can never be stripped away. Borrowed
/// words that contain a negation or pick one of several options may change what was answered,
/// and the proposition would carry that change: those turns are recorded again instead.
fn without_question_words<'a>(
    student: &'a str,
    quote: &str,
    question: Option<&str>,
) -> Option<&'a str> {
    let added = borrowed_words(student, quote, question)?;
    let options = folded(question?);
    let unclear = added.contains(|c| NEGATIONS.contains(c))
        || words(&added).any(|w| LATIN_NEGATIONS.contains(&w) || w.ends_with("n't"))
        || options.contains(['或', '抑'])
        || options.contains("還是")
        || options.contains("还是")
        || words(&options).any(|w| w == "or" || w == "o");
    (!unclear).then(|| student.trim())
}

fn words(folded: &str) -> impl Iterator<Item = &str> {
    folded.split(|c: char| !c.is_alphanumeric() && c != '\'')
}

/// What the quote adds to a short answer, when all of it comes from the question.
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

/// A request can be made without a question mark ("請你舉一個例子。"). Finding one of these words
/// only means Rust cannot be sure that nothing was asked.
pub(super) fn may_ask_without_mark(reply: &str) -> bool {
    const CHINESE: [&str; 24] = [
        "請",
        "请",
        "舉例",
        "舉個",
        "舉一",
        "举例",
        "举个",
        "举一",
        "說說",
        "说说",
        "想想",
        "想一想",
        "試著",
        "试着",
        "告訴",
        "告诉",
        "解釋",
        "解释",
        "什麼",
        "什么",
        "怎",
        "哪",
        "嗎",
        "呢",
    ];
    const LATIN: [&str; 24] = [
        "tell",
        "explain",
        "describe",
        "give",
        "consider",
        "imagine",
        "name",
        "what",
        "why",
        "how",
        "which",
        "who",
        "dime",
        "cuéntame",
        "explica",
        "explícame",
        "describe",
        "imagina",
        "considera",
        "qué",
        "cómo",
        "cuál",
        "quién",
        "dame",
    ];
    let reply = folded(reply).to_lowercase();
    !reply.contains(QUESTION_MARKS)
        && (CHINESE.iter().any(|w| reply.contains(w)) || words(&reply).any(|w| LATIN.contains(&w)))
}

/// The reply asks nothing, but `next_question` describes a question the student never saw.
/// Every other change of this turn stays. A critical debt is a claim about the student's
/// reasoning, so a question tied to one is not removed here.
fn undelivered_question(out: &mut Normalized, reply: &str) {
    let b = &out.value;
    let Some(text) = b["next_question"]["text"].as_str() else {
        return;
    };
    let wanted = core(text);
    if reply.trim().is_empty()
        || reply.contains(QUESTION_MARKS)
        || may_ask_without_mark(reply)
        || wanted.is_empty()
        || folded(reply).contains(&wanted)
    {
        return;
    }
    let opened = index(&b["next_question"]["debt"], "debt:")
        .filter(|&i| b["debt_operations"][i]["op"] == "OPEN");
    if let Some(i) = opened {
        if is_critical(&b["debt_operations"][i]) {
            return;
        }
        remove_debt(&mut out.value, i);
        out.note(
            "debt_for_undelivered_question",
            format!("/debt_operations/{i}"),
        );
    }
    out.value["next_question"] = Value::Null;
    out.note("question_not_delivered", "/next_question".into());
}

/// The student answered the pending question, but the answer was put on a new line that has no
/// claim of its own. Such a line is never valid, and the debt it resolves names the right one.
fn answer_on_its_own_line(out: &mut Normalized, ledger: &Registry) {
    let b = &out.value;
    let Some(debt) = ledger
        .pending_question
        .as_ref()
        .and_then(|q| q.debt.as_ref())
        .and_then(|id| {
            ledger
                .debts
                .iter()
                .find(|d| d.id == *id && d.status == "open")
        })
    else {
        return;
    };
    let events = list(b, "events");
    let resolves = list(b, "debt_operations")
        .iter()
        .any(|op| op["op"] == "RESOLVE" && op["debt"] == debt.id.as_str());
    if !resolves || events.iter().any(|e| e["branch"] == debt.branch.as_str()) {
        return;
    }
    let on = |line: &Value| {
        events
            .iter()
            .filter(|e| e["branch"] == *line)
            .collect::<Vec<_>>()
    };
    let mut lines = list(b, "branch_operations")
        .iter()
        .enumerate()
        .filter(|(_, op)| {
            op["op"] == "ADD"
                && op["supersedes"].is_null()
                && matches!(on(&op["reference"]).as_slice(), [e]
                    if serde_json::from_value::<EventType>(e["kind"].clone())
                        .is_ok_and(|kind| kind != EventType::CoreClaim && supports_debt(debt.kind, kind)))
        })
        .map(|(i, op)| (i, op["reference"].clone()));
    let (Some((i, line)), None) = (lines.next(), lines.next()) else {
        return;
    };
    let target = json!(debt.branch);
    for group in ["events", "debt_operations"] {
        for item in objects(&mut out.value, group) {
            if item["branch"] == line {
                item["branch"] = target.clone();
            }
        }
    }
    if let Some(slot) = out.value.pointer_mut("/next_question/branch")
        && *slot == line
    {
        *slot = target;
    }
    if let Some(ops) = out.value["branch_operations"].as_array_mut() {
        ops.remove(i);
    }
    out.note(
        "answer_moved_to_debt_line",
        format!("/branch_operations/{i}"),
    );
}

/// The next question cannot wait on a debt that this same turn closes. The question itself and
/// its line stay.
fn question_on_closed_debt(out: &mut Normalized) {
    let debt = &out.value["next_question"]["debt"];
    if debt.is_string()
        && list(&out.value, "debt_operations")
            .iter()
            .any(|op| op["op"] != "OPEN" && op["debt"] == *debt)
    {
        out.value["next_question"]["debt"] = Value::Null;
        out.note("question_debt_closed", "/next_question/debt".into());
    }
}

/// With no pending question there is nothing to answer. If the ledger already holds the same
/// fact, the event adds nothing and only its kind is wrong. A new fact is left to validation.
fn restated_answer(out: &mut Normalized, ledger: &Registry) -> bool {
    if ledger.pending_question.is_some() {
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
        if answers && known {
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
    // Nothing on this line could ever be the source, so no other reference would be valid
    // either. Merging lines moves events between them: leave that to validation.
    let impossible = here.is_empty()
        && !ledger.events.iter().any(|e| e.active && e.branch == branch)
        && !list(b, "branch_operations")
            .iter()
            .any(|op| op["op"] == "MERGE");
    if impossible && !is_critical(op) {
        Source::Omit
    } else {
        Source::Keep
    }
}

/// Taking back an event twice, or one that is already inactive, changes nothing. A reference
/// that does not exist may stand for a real event, so it stays and validation rejects it.
fn invalidated_events(out: &mut Normalized, ledger: &Registry) {
    for i in 0..list(&out.value, "branch_operations").len() {
        let Some(ids) = out.value["branch_operations"][i]
            .get_mut("invalidate_events")
            .and_then(Value::as_array_mut)
        else {
            continue;
        };
        let before = ids.len();
        let mut seen = Vec::new();
        ids.retain(|v| {
            let inactive = ledger
                .events
                .iter()
                .any(|e| !e.active && *v == e.id.as_str());
            let keep = !v.is_string() || (!inactive && !seen.contains(v));
            seen.push(v.clone());
            keep
        });
        if ids.len() != before {
            let path = format!("/branch_operations/{i}/invalidate_events");
            out.note("invalidated_event_redundant", path);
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
        let n = normalize(&b, &c, "為什麼？");
        assert_eq!(n.value, b);
        assert!(n.changes.is_empty());
        assert!(validate(&c, &n.value, "為什麼？").is_ok());
    }

    #[test]
    fn phantom_question_keeps_the_student_evidence() {
        let c = context("會檢舉");
        let mut b = claim("會檢舉");
        b["debt_operations"] = json!([open("event:0")]);
        b["next_question"] = json!({"text":"為什麼？","branch":"NEW1","debt":"debt:0","opens_topic":false,"pending_label":null});
        let reply = "你的立場是會檢舉。";
        assert_eq!(validate(&c, &b, reply), Err("question_reply_mismatch"));
        let n = normalize(&b, &c, reply);
        let r = validate(&c, &n.value, reply).unwrap();
        assert_eq!((r.events.len(), r.debts.len()), (1, 0));
        assert!(r.pending_question.is_none());
        assert_eq!(
            rules(&n),
            ["debt_for_undelivered_question", "question_not_delivered"]
        );
        // A question that was asked, a prompt without a question mark, or a critical conflict.
        assert!(
            normalize(&b, &c, "換個方式說，你怎麼看？")
                .changes
                .is_empty()
        );
        assert!(normalize(&b, &c, "請說說為什麼。").changes.is_empty());
        for asked in ["那請你舉一個朋友的例子。", "Tell me about a friend."] {
            assert!(normalize(&b, &c, asked).changes.is_empty(), "{asked}");
        }
        b["debt_operations"][0]["critical"] = json!(true);
        assert!(normalize(&b, &c, reply).changes.is_empty());
    }

    #[test]
    fn phantom_question_does_not_close_an_existing_debt() {
        let c = context("會檢舉");
        let mut b = claim("會檢舉");
        b["debt_operations"] =
            json!([{"op":"RESOLVE","debt":"D1","evidence":"會檢舉"},open("event:0")]);
        b["next_question"] = json!({"text":"為什麼？","debt":"D1"});
        let n = normalize(&b, &c, "好。");
        assert!(n.value["next_question"].is_null());
        assert_eq!(list(&n.value, "debt_operations").len(), 2);
    }

    #[test]
    fn evidence_is_copied_from_the_student() {
        let c = context("我覺得「公平」很重要，所以會檢舉。");
        let mut b = claim("公平 很重要,所以會檢舉");
        b["events"][0]["evidence"] = json!("\"公平\"很重要,所以會檢舉!");
        assert_eq!(validate(&c, &b, "好。"), Err("invalid_evidence"));
        let n = normalize(&b, &c, "好。");
        assert_eq!(n.value["events"][0]["evidence"], "公平」很重要，所以會檢舉");
        // Missing quotation marks are different text: still rejected, never guessed.
        assert_eq!(rules(&n), ["evidence_punctuation"]);
        assert_eq!(validate(&c, &n.value, "好。"), Err("invalid_evidence"));
        b["branch_operations"][0]["evidence"] = json!("很重要, 所以會檢舉");
        assert!(validate(&c, &normalize(&b, &c, "好。").value, "好。").is_ok());
    }

    #[test]
    fn short_answer_drops_words_borrowed_from_the_question() {
        for quote in ["會檢舉", "我會檢舉。", "會，檢舉"] {
            let c = second_turn("換作是朋友，你會檢舉嗎？", "會。");
            let b = reason(quote);
            assert_eq!(validate(&c, &b, "好。"), Err("invalid_evidence"));
            let n = normalize(&b, &c, "好。");
            assert_eq!(n.value["events"][0]["evidence"], "會。", "{quote}");
            assert!(validate(&c, &n.value, "好。").is_ok());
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
            let n = normalize(&reason(quote), &c, "好。");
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
        let n = normalize(&b, &c, "好。");
        assert_eq!(rules(&n), ["event_same_quote"]);
        assert_eq!(n.changes[0]["path"], "/events/1");
        assert_eq!(n.value["progress_class"], "IMPORTANT_CLARIFICATION");
        assert!(validate(&c, &n.value, "好。").is_ok());
        // Two different facts, or two kinds of the same one: the order must not decide.
        for (field, other) in [("proposition", "乙"), ("kind", "NEW_REASON")] {
            let mut two = b.clone();
            two["events"][1][field] = json!(other);
            for _ in 0..2 {
                assert!(normalize(&two, &c, "好。").changes.is_empty(), "{field}");
                two["events"].as_array_mut().unwrap().reverse();
            }
        }
        // Another line, or an operation that may need either event: not decided here.
        b["events"][1]["branch"] = json!("NEW1");
        assert!(normalize(&b, &c, "好。").changes.is_empty());
        b["events"][1]["branch"] = json!("B1");
        b["debt_operations"] = json!([{"op":"RESOLVE","debt":"D1","evidence":"會"}]);
        assert!(normalize(&b, &c, "好。").changes.is_empty());
    }

    #[test]
    fn missing_source_event_is_bound_when_only_one_fits() {
        let c = context("會檢舉");
        for source in ["event:7", "E9"] {
            let mut b = claim("會檢舉");
            b["debt_operations"] = json!([open(source)]);
            assert_eq!(validate(&c, &b, "好。"), Err("unknown_source_event"));
            let n = normalize(&b, &c, "好。");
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
        assert!(normalize(&b, &c, "好。").changes.is_empty());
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
        let n = normalize(&b, &c, "好。");
        assert_eq!(n.value["debt_operations"][0]["source_event"], "E1");
        assert!(validate(&c, &n.value, "好。").is_ok());
        b.as_object_mut().unwrap().remove("progress_class");
        assert_eq!(
            normalize(&b, &c, "好。").value["progress_class"],
            "NO_PROGRESS"
        );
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
        assert!(
            normalize(&b, &c, "好。").changes.is_empty(),
            "two candidates"
        );
        b["debt_operations"][0]["evidence"] = json!("因為公平");
        let n = normalize(&b, &c, "好。");
        assert_eq!(n.value["debt_operations"][0]["source_event"], "event:1");
        // A real event on another line is a different mistake.
        b["debt_operations"][0]["source_event"] = json!("event:0");
        b["debt_operations"][0]["branch"] = json!("NEW2");
        assert!(normalize(&b, &c, "好。").changes.is_empty(), "wrong line");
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
        let n = normalize(&b, &c, "為什麼？");
        assert_eq!(rules(&n), ["debt_without_source"]);
        assert_eq!(list(&n.value, "debt_operations").len(), 1);
        assert!(n.value["next_question"]["debt"].is_null());
        assert_eq!(n.value["next_question"]["text"], "為什麼？");
        b["debt_operations"][0]["kind"] = json!("CORE_CONTRADICTION");
        assert!(normalize(&b, &c, "為什麼？").changes.is_empty());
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
        let n = normalize(&b, &c, "好。");
        assert_eq!(
            n.value["branch_operations"][0]["invalidate_events"],
            json!(["E1", "E8"])
        );
        let r = validate(&c, &n.value, "好。");
        assert_eq!(r, Err("unknown_event"), "E8 may stand for a real event");
        b["branch_operations"][0]["invalidate_events"] = json!(["E1", "E1"]);
        let mut r = validate(&c, &normalize(&b, &c, "好。").value, "好。").unwrap();
        assert_eq!(r.events.iter().filter(|e| e.active).count(), 1);
        // Already inactive: nothing left to take back.
        r.pending_question = None;
        let mut later = c;
        later.registry = r;
        later.student_id = Uuid::new_v4();
        b["branch_operations"][0]["invalidate_events"] = json!(["E1"]);
        let n = normalize(&b, &later, "好。");
        assert_eq!(
            n.value["branch_operations"][0]["invalidate_events"],
            json!([])
        );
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
    fn short_answer_on_a_new_line_returns_to_the_line_of_its_question() {
        let c = asked_about_a_premise("看規則");
        let mut b = claim("看規則");
        b["events"][0]["kind"] = json!("PREMISE_CLARIFIED");
        b["events"][0]["proposition"] = json!("看規則");
        b["branch_operations"][0]["proposition"] = json!("看規則");
        b["progress_class"] = json!("IMPORTANT_CLARIFICATION");
        b["debt_operations"] = json!([{"op":"RESOLVE","debt":"D1","evidence":"看規則"}]);
        b["next_question"] = json!({"text":"規則錯了呢？","branch":"NEW1","debt":"D1",
            "opens_topic":false,"pending_label":null});
        assert_eq!(
            validate(&c, &b, "規則錯了呢？").unwrap_err(),
            "unsupported_debt_resolution"
        );
        let n = normalize(&b, &c, "規則錯了呢？");
        assert_eq!(
            rules(&n),
            ["answer_moved_to_debt_line", "question_debt_closed"]
        );
        let r = validate(&c, &n.value, "規則錯了呢？").unwrap();
        assert_eq!((r.branches.len(), r.events.len()), (1, 2));
        assert_eq!(r.debts[0].status, "resolved");
        let q = r.pending_question.unwrap();
        assert_eq!(q.branch.as_deref(), Some(r.branches[0].id.as_str()));
        // A line with a claim of its own is a new position, and stays where it is.
        b["events"][0]["kind"] = json!("CORE_CLAIM");
        assert!(!rules(&normalize(&b, &c, "規則錯了呢？")).contains(&"answer_moved_to_debt_line"));
        // An event that cannot answer this kind of debt is not moved either.
        b["events"][0]["kind"] = json!("NEW_REASON");
        assert!(!rules(&normalize(&b, &c, "規則錯了呢？")).contains(&"answer_moved_to_debt_line"));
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
        let n = normalize(&b, &c, "朋友呢？");
        assert_eq!(n.value["progress_class"], "NO_PROGRESS");
        let r = validate(&c, &n.value, "朋友呢？").unwrap();
        assert_eq!((r.events.len(), r.debts.len()), (1, 1));
        assert_eq!(r.pending_question.unwrap().text, "朋友呢？");
        // A fact the ledger does not hold must not disappear silently.
        b["events"][0]["proposition"] = json!("看情況");
        let n = normalize(&b, &c, "朋友呢？");
        assert_eq!(
            validate(&c, &n.value, "朋友呢？").unwrap_err(),
            "unasked_question"
        );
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
        let n = normalize(&b, &c, "好。");
        assert_eq!(n.value, claim("會檢舉"));
        assert!(n.changes.is_empty());
        assert_eq!(normalize(&json!([]), &c, "好。").value, json!([]));
    }
}
