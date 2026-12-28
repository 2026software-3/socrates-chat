// Replay one historical prefix at a time. Never reuse experimental edits as facts.
#![expect(clippy::print_stdout, reason = "這是在終端機看結果的唯讀診斷工具")]
use super::*;
use crate::exploration_store::{
    bind_rejected_question, context_complete, honor_offered_close, parse_batch,
};
use std::collections::BTreeMap;

#[derive(FromRow)]
struct Row {
    revision: i64,
    student_message_id: Uuid,
    ai_message_id: Uuid,
    student: String,
    reply: String,
    heard: bool,
    accepted: bool,
    reason: String,
    batch: Option<Json<Value>>,
    original_batch: Option<Json<Value>>,
    initial_reason: Option<String>,
    base_revision: Option<i64>,
    historical: bool,
    normalized: bool,
}

/// Rows saved by an earlier version were validated without `normalize`.
const ROWS: &str = "SELECT e.revision,e.student_message_id,e.ai_message_id,m.content student,a.content reply,
        coalesce((e.debug->>'previous_question_heard')::boolean,true) heard, e.accepted,e.reason,e.batch,
        j.original_batch,j.initial_reason,j.base_revision,
        coalesce((e.debug->>'async_repair')::boolean,false) historical,
        coalesce(e.debug->>'ledger_version'=$3,false) normalized
        FROM exploration_evaluations e JOIN messages m ON m.id=e.student_message_id AND m.conversation_id=e.conversation_id
        JOIN messages a ON a.id=e.ai_message_id AND a.conversation_id=e.conversation_id
        LEFT JOIN exploration_repair_jobs j ON j.conversation_id=e.conversation_id
          AND j.student_message_id=e.student_message_id AND j.ai_message_id=e.ai_message_id
        WHERE e.conversation_id=$1 AND e.rule_version=$2 ORDER BY e.revision";

fn run(c: &Context, row: &Row, v: Option<&Value>, historical: bool) -> (Registry, bool, String) {
    let gate = if row.reason.starts_with("review_") {
        v.and_then(|raw| dialogue::review(raw, &c.student_text))
    } else {
        None
    };
    run_mapped(c, c, row, v, historical, gate, row.normalized)
}
fn run_mapped(
    c: &Context,
    source: &Context,
    row: &Row,
    v: Option<&Value>,
    historical: bool,
    gate: Option<&'static str>,
    guarded: bool,
) -> (Registry, bool, String) {
    let mut next = c.registry.clone();
    let normalized = v
        .filter(|_| row.normalized)
        .map(|raw| normalize::normalize(raw, source).value);
    let v = normalized.as_ref().or(v);
    let b = if row.reason == control::UNSCORED {
        Err(control::UNSCORED)
    } else if context_complete(&next) {
        v.ok_or("missing_metadata")
            .and_then(|raw| parse_batch(source, raw))
    } else {
        Err("context_budget_incomplete")
    };
    let result = b.as_ref().map_err(|s| *s).and_then(|batch| {
        if let Some(code) = gate {
            return Err(code);
        }
        // A background row does not say here whether it was patched or rebuilt; the
        // rebuild rules are the wider ones, and the saved result is compared below.
        let origin = if historical {
            Origin::Rebuilt
        } else {
            Origin::Live
        };
        super::apply(
            &mut next,
            batch,
            TurnEvidence {
                student_id: c.student_id,
                student_text: &c.student_text,
                reply_text: &row.reply,
                previous_question_heard: c.previous_question_heard,
            },
            origin,
            guarded,
        )
    });
    let ok = result.is_ok();
    let reason = match result {
        Ok(mut e) => {
            if !historical {
                honor_offered_close(c, b.as_ref().unwrap(), &mut next, &mut e);
            } else if next.candidate == Candidate::WrappingUp {
                next.candidate = Candidate::ConvergeReady;
                next.reason = "REPAIR_WAIT_FOR_LIVE_TURN".into();
                e.reason = next.reason.clone();
            }
            e.reason.to_string()
        }
        Err(reason) => {
            next.revision = c.registry.revision + 1;
            if reason != control::UNSCORED {
                next.partial = true;
                next.rejected_turns += 1;
            }
            bind_rejected_question(
                &mut next,
                b.as_ref().ok(),
                c.student_id,
                &row.reply,
                row.heard,
                reason,
            );
            reason.to_string()
        }
    };
    next.record_delivered_reply(row.ai_message_id, c.student_id, &row.reply, ok);
    (next, ok, reason)
}

#[tokio::test]
#[ignore = "R3.4 local historical replay only"]
async fn historical_read_only() {
    let job: i64 = std::env::var("R31_JOB")
        .expect("use ZIP replay")
        .parse()
        .unwrap();
    let pool = PgPool::connect(&std::env::var("DATABASE_URL").unwrap())
        .await
        .unwrap();
    let mut tx = pool.begin().await.unwrap();
    sqlx::query("SET TRANSACTION ISOLATION LEVEL REPEATABLE READ, READ ONLY")
        .execute(&mut *tx)
        .await
        .unwrap();
    let (id, Json(saved), version): (Uuid, Json<Registry>, String) = sqlx::query_as(
        "SELECT s.conversation_id,s.state,s.prompt_version FROM exploration_states s
        JOIN exploration_repair_jobs j USING(conversation_id) WHERE j.id=$1 AND s.repair_enabled",
    )
    .bind(job)
    .fetch_optional(&mut *tx)
    .await
    .unwrap()
    .expect("Missing R3 job. Set R31_JOB to an existing repair id.");
    let rows: Vec<Row> = sqlx::query_as(ROWS)
        .bind(id)
        .bind(super::super::local_rule_version(&saved))
        .bind(normalize::LEDGER_VERSION)
        .fetch_all(&mut *tx)
        .await
        .unwrap();
    tx.rollback().await.unwrap();
    assert_eq!(rows.len() as u64, saved.revision, "incomplete history");
    let mut reg = Registry::new(saved.parameters.clone()).unwrap();
    reg.local_autonomy = true;
    let mut stable = reg.clone();
    let mut credited = 0usize;
    let mut flagged = 0usize;
    let mut lost = 0usize;
    let mut chain = reg.clone();
    let mut chain_ok = 0usize;
    let mut changed = 0usize;
    let mut blocked = 0usize;
    let mut local = 0;
    let mut rescued = 0;
    let mut accepted = 0;
    let mut unbound = 0;
    let mut tested = 0;
    for row in &rows {
        assert_eq!(row.revision, reg.revision as i64 + 1, "revision gap");
        let c = Context {
            prompt_version: version.clone(),
            registry: reg,
            student_id: row.student_message_id,
            student_text: row.student.clone(),
            previous_question_heard: row.heard,
            prompts: crate::exploration_socratic::prompts::Prompts::built_in(),
        };
        assert!(eligible(&c));
        let (original, ok, reason) = run(&c, row, row.batch.as_ref().map(|v| &v.0), row.historical);
        assert!(
            ok == row.accepted && reason == row.reason,
            "baseline mismatch at revision {} ({reason} vs {}), stop",
            row.revision,
            row.reason
        );
        accepted += usize::from(ok);
        let mut alternate = None;
        let mut outcome = "no_job".to_owned();
        if let Some(err) = row.initial_reason.as_deref() {
            outcome = "requires_model_or_review".into();
            if row.base_revision == Some(c.registry.revision as i64)
                && matches!(err, "question_reply_mismatch" | "missing_question_binding")
                && let Some(raw) = &row.original_batch
            {
                let (_, original_ok, original_reason) = run(&c, row, Some(&raw.0), false);
                assert!(
                    !original_ok && original_reason == err,
                    "original mismatch at {}",
                    row.revision
                );
                tested += 1;
                let previous = c
                    .registry
                    .pending_question
                    .as_ref()
                    .map(|q| q.text.as_str());
                if let Some((candidate, method)) = patch::delivered(&raw.0, &row.reply, previous) {
                    alternate = Some(candidate.clone());
                    let (trial, pass, why) = run(&c, row, Some(&candidate), true);
                    if pass {
                        local += 1;
                        rescued += usize::from(!ok);
                        if method != "local_text" {
                            unbound += 1;
                            let q = trial
                                .pending_question
                                .as_ref()
                                .expect("missing visible question");
                            assert!(
                                q.debt.is_none()
                                    && q.branch.is_none()
                                    && q.text == row.reply.trim()
                            );
                        }
                        outcome = format!("{method}/pass");
                    } else {
                        outcome = format!("{method}/rejected/{why}");
                    }
                } else {
                    outcome = "local_ambiguous".into();
                }
            }
        }
        println!(
            "rev={} initial={} saved={} R32={}",
            row.revision,
            row.initial_reason.as_deref().unwrap_or("-"),
            reason,
            outcome
        );
        if matches!(row.revision, 5 | 7 | 12 | 16) {
            diagnose(&c, row);
        }
        // Hold the delivered transcript and all other saved results fixed.
        let cc = Context {
            registry: chain,
            ..c.clone()
        };
        let raw = alternate
            .as_ref()
            .or_else(|| row.batch.as_ref().map(|a| &a.0));
        // Hold the old namespace fixed. The original rejection can hide an unsafe
        // contradiction behind a successful local question repair.
        let sc = Context {
            registry: stable,
            ..c.clone()
        };
        let first = row
            .original_batch
            .as_ref()
            .filter(|_| row.base_revision == Some(c.registry.revision as i64))
            .map(|v| &v.0);
        let first_gate = first.and_then(|v| dialogue::review(v, &row.student));
        let gate = first_gate.or_else(|| raw.and_then(|v| dialogue::review(v, &row.student)));
        let chosen = if first_gate.is_some() { first } else { raw };
        let (sn, good, status) = run_mapped(
            &sc,
            &c,
            row,
            chosen,
            row.historical || alternate.is_some(),
            gate,
            row.normalized,
        );
        credited += usize::from(good);
        flagged += usize::from(gate.is_some());
        lost += usize::from(ok && !good);
        println!(
            "R34 rev={} accepted={} reason={} review={} active_lines={} open_debts={} candidate={:?}",
            row.revision,
            good,
            status,
            gate.is_some(),
            sn.branches.iter().filter(|b| b.status == "active").count(),
            sn.debts.iter().filter(|d| d.status == "open").count(),
            sn.candidate
        );
        stable = sn;
        let alias_shift = raw.is_some_and(|v| {
            let resolve = |ctx: &Context| {
                parse_batch(ctx, v)
                    .ok()
                    .and_then(|b| serde_json::to_value(b).ok())
            };
            resolve(&c) != resolve(&cc)
        });
        // If short IDs moved, do not bind the historical input to a new object.
        let (next, pass, why) = run(
            &cc,
            row,
            if alias_shift { None } else { raw },
            row.historical || alternate.is_some(),
        );
        blocked += usize::from(alias_shift);
        chain_ok += usize::from(pass);
        let branch = next.branches != original.branches;
        let event = next.events != original.events;
        let debt = next.debts != original.debts;
        let question = next.pending_question != original.pending_question;
        let a = &original.scores;
        let b = &next.scores;
        let score = a.p != b.p || a.d != b.d || a.h != b.h || a.f != b.f;
        let drift = branch
            || event
            || debt
            || question
            || score
            || next.candidate != original.candidate
            || ok != pass;
        changed += usize::from(drift);
        println!(
            "chain rev={} accepted={} reason={} review={} branches={} events={} debts={} pending={} PHDF={:?}->{:?} candidate={:?}->{:?}",
            row.revision,
            pass,
            if alias_shift {
                "reference_drift_blocked"
            } else {
                why.as_str()
            },
            drift,
            branch,
            event,
            debt,
            question,
            (a.p, a.h, a.d, a.f),
            (b.p, b.h, b.d, b.f),
            original.candidate,
            next.candidate
        );
        chain = next;
        reg = original;
    }
    println!(
        "fixed_transcript_chain={chain_ok}/{} drift_turns={changed} blocked_reference_changes={blocked} new_model_calls=0",
        rows.len()
    );
    println!(
        "R34 stable_id_chain={credited}/{} review_flags={flagged} lost_from_saved={lost} transcript_fixed=true no_generation=true",
        rows.len()
    );
    assert_eq!(reg.rejected_turns, saved.rejected_turns);
    println!(
        "verified baseline={accepted}/{} local_pass={local} rescued_on_original_prefix={rescued} tested={tested} unbound={unbound} model_calls=0 writes=0",
        rows.len()
    );
}

fn diagnose(c: &Context, row: &Row) {
    let ledger = socratic::ledger(c);
    let ids = |k: &str| {
        ledger[k]
            .as_array()
            .into_iter()
            .flatten()
            .map(|v| v["id"].clone())
            .collect::<Vec<_>>()
    };
    let events = ledger["events"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|e| json!([e["id"], e["line"]]))
        .collect::<Vec<_>>();
    println!(
        "diag rev={} active={} event_lines={} debts={}",
        row.revision,
        json!(ids("lines")),
        json!(events),
        json!(ids("open_debts"))
    );
    let input = if row.initial_reason.is_some() {
        row.original_batch.as_ref()
    } else {
        row.batch.as_ref()
    };
    let Some(b) = input else {
        println!("original_unavailable");
        return;
    };
    for group in [
        "branch_operations",
        "events",
        "debt_operations",
        "next_question",
    ] {
        let v = &b.0[group];
        let list = if group == "next_question" {
            std::slice::from_ref(v)
        } else {
            v.as_array().map(Vec::as_slice).unwrap_or_default()
        };
        for (i, op) in list.iter().enumerate() {
            let mut fields = json!({});
            for field in [
                "op",
                "kind",
                "reference",
                "branch",
                "into",
                "source_event",
                "supporting_event",
                "debt",
                "supersedes",
            ] {
                if let Some(t) = op[field].as_str() {
                    fields[field] = if t.len() <= 24
                        && t.chars()
                            .all(|c| c.is_ascii_alphanumeric() || "_:.-".contains(c))
                    {
                        json!(t)
                    } else {
                        json!("<redacted>")
                    };
                }
            }
            if let Some(q) = op["evidence"].as_str() {
                fields["quote_check"] = json!(policy::evidence_check(&c.student_text, q));
            }
            println!("  {group}[{i}] {fields}");
        }
    }
}

/// Before and after `normalize`, on the same saved prefix and with no model call.
#[derive(Default, Debug)]
struct Comparison {
    turns: usize,
    before: usize,
    after: usize,
    /// Accepted before, rejected for good after. Must stay zero.
    lost: usize,
    /// Accepted before, now sent to the background to be recorded again.
    again: usize,
    /// Accepted both times, but the ledger differs.
    changed: usize,
    rejected_before: BTreeMap<String, usize>,
    rejected_after: BTreeMap<String, usize>,
    rules: BTreeMap<String, usize>,
}

/// Every turn is judged on what the model sent live, not on what a repair made of it.
/// `Err` means the saved history cannot be reproduced, so it is not compared.
fn compare(
    rows: &mut [Row],
    parameters: &crate::dialogue_scoring::Parameters,
    version: &str,
    total: &mut Comparison,
) -> Result<(), &'static str> {
    let mut registry = Registry::new(parameters.clone())?;
    registry.local_autonomy = true;
    let mut found = Vec::new();
    for row in rows {
        if row.revision != registry.revision as i64 + 1 {
            return Err("revision gap");
        }
        let c = Context {
            prompt_version: version.to_owned(),
            registry,
            student_id: row.student_message_id,
            student_text: row.student.clone(),
            previous_question_heard: row.heard,
            prompts: crate::exploration_socratic::prompts::Prompts::built_in(),
        };
        let saved = row.batch.as_ref().map(|v| &v.0);
        let (next, ok, reason) = run(&c, row, saved, row.historical);
        if ok != row.accepted || reason != row.reason {
            return Err("saved result not reproduced");
        }
        // A turn queued behind another repair was recorded without a ledger.
        let live = match (&row.original_batch, row.base_revision) {
            (Some(raw), Some(base)) if base == c.registry.revision as i64 => Some(raw.0.clone()),
            (_, Some(_)) => None,
            _ => saved.cloned(),
        };
        if reason != control::UNSCORED
            && let Some(raw) = live
        {
            let gate = |v: &Value| dialogue::review(v, &row.student);
            let n = normalize::normalize(&raw, &c);
            row.normalized = false;
            let before = run_mapped(&c, &c, row, Some(&raw), false, gate(&raw), false);
            let review = gate(&raw).or_else(|| gate(&n.value));
            let after = run_mapped(&c, &c, row, Some(&n.value), false, review, true);
            found.push((before, after, n.changes));
        }
        registry = next;
    }
    for ((old, was, old_reason), (new, is, new_reason), changes) in found {
        total.turns += 1;
        total.before += usize::from(was);
        total.after += usize::from(is);
        let again = retryable(&new_reason);
        total.again += usize::from(was && !is && again);
        total.lost += usize::from(was && !is && !again);
        total.changed += usize::from(was && is && old != new);
        if !was {
            *total.rejected_before.entry(old_reason).or_default() += 1;
        }
        if !is {
            *total.rejected_after.entry(new_reason).or_default() += 1;
        }
        for change in changes {
            let rule = change["rule"].as_str().unwrap_or_default().to_owned();
            *total.rules.entry(rule).or_default() += 1;
        }
    }
    Ok(())
}

/// `DATABASE_URL=... cargo test --lib before_after_read_only -- --ignored --nocapture`
/// Prints counts only, never message text.
#[tokio::test]
#[ignore = "R3.12 local historical comparison only"]
async fn before_after_read_only() {
    let pool = PgPool::connect(&std::env::var("DATABASE_URL").unwrap())
        .await
        .unwrap();
    let mut tx = pool.begin().await.unwrap();
    sqlx::query("SET TRANSACTION ISOLATION LEVEL REPEATABLE READ, READ ONLY")
        .execute(&mut *tx)
        .await
        .unwrap();
    let conversations: Vec<(Uuid, Json<Registry>, String)> = sqlx::query_as(
        "SELECT conversation_id,state,prompt_version FROM exploration_states
         WHERE repair_enabled AND prompt_version=$1 ORDER BY conversation_id",
    )
    .bind(LOCAL_PROMPT_VERSION)
    .fetch_all(&mut *tx)
    .await
    .unwrap();
    let mut total = Comparison::default();
    let mut skipped = BTreeMap::<&str, usize>::new();
    for (id, Json(saved), version) in &conversations {
        let mut rows: Vec<Row> = sqlx::query_as(ROWS)
            .bind(id)
            .bind(super::super::local_rule_version(saved))
            .bind(normalize::LEDGER_VERSION)
            .fetch_all(&mut *tx)
            .await
            .unwrap();
        if let Err(why) = compare(&mut rows, &saved.parameters, version, &mut total) {
            *skipped.entry(why).or_default() += 1;
        }
    }
    tx.rollback().await.unwrap();
    println!(
        "conversations={} skipped={skipped:?}\n{total:#?}",
        conversations.len()
    );
    assert!(total.turns > 0, "nothing could be compared");
    assert_eq!(total.lost, 0, "normalisation must not reject a valid turn");
}

/// What other parameters would have said in saved conversations: scores and hints per turn, never
/// message text. Saved batches do not say what the student added, so an empty record is unknown.
/// `PARAMETERS=file.json DATABASE_URL=... cargo test --lib hints_read_only -- --ignored --nocapture`
#[tokio::test]
#[ignore = "local historical comparison only"]
async fn hints_read_only() {
    let file = std::fs::read_to_string(std::env::var("PARAMETERS").unwrap()).unwrap();
    let parameters: crate::dialogue_scoring::Parameters = serde_json::from_str(&file).unwrap();
    parameters.validate().unwrap();
    let pool = PgPool::connect(&std::env::var("DATABASE_URL").unwrap())
        .await
        .unwrap();
    let mut tx = pool.begin().await.unwrap();
    sqlx::query("SET TRANSACTION ISOLATION LEVEL REPEATABLE READ, READ ONLY")
        .execute(&mut *tx)
        .await
        .unwrap();
    let conversations: Vec<(Uuid, Json<Registry>)> = sqlx::query_as(
        "SELECT conversation_id,state FROM exploration_states
         WHERE repair_enabled AND prompt_version=$1 ORDER BY conversation_id",
    )
    .bind(LOCAL_PROMPT_VERSION)
    .fetch_all(&mut *tx)
    .await
    .unwrap();
    for (id, Json(saved)) in &conversations {
        let rows: Vec<Row> = sqlx::query_as(ROWS)
            .bind(id)
            .bind(super::super::local_rule_version(saved))
            .bind(normalize::LEDGER_VERSION)
            .fetch_all(&mut *tx)
            .await
            .unwrap();
        println!("conversation {id}");
        let mut registry = Registry::new(parameters.clone()).unwrap();
        registry.local_autonomy = true;
        for row in &rows {
            let c = Context {
                prompt_version: LOCAL_PROMPT_VERSION.into(),
                registry,
                student_id: row.student_message_id,
                student_text: row.student.clone(),
                previous_question_heard: row.heard,
                prompts: crate::exploration_socratic::prompts::Prompts::built_in(),
            };
            let (next, ok, reason) = run(&c, row, row.batch.as_ref().map(|v| &v.0), row.historical);
            registry = next;
            let s = &registry.scores;
            println!(
                "rev={} p={:.0} d={:.0} h={:.3} f={:.3} can_end={} stalled={} point={} same_outcome={} {reason}",
                row.revision,
                s.p,
                s.d,
                s.h,
                s.f,
                guidance::can_end(&registry),
                guidance::stalled(&registry),
                guidance::open_point(&registry).map_or(Value::Null, |p| p["kind"].clone()),
                ok == row.accepted,
            );
        }
    }
    tx.rollback().await.unwrap();
}

/// The failures of the 12/28 log, rebuilt from synthetic text.
#[test]
fn synthetic_dialogue_before_and_after() {
    let base = json!({"schema_version":"addc-events-v0.2","relation":"related","branch_operations":[],
        "events":[],"debt_operations":[],"progress_class":"NO_PROGRESS","engagement":"answer",
        "next_question":null,"current_topic_status":"open","wrapup_intent":"none",
        "major_change":false,"context_incomplete":false});
    let with = |fields: Value| {
        let mut b = base.clone();
        for (k, v) in fields.as_object().unwrap() {
            b[k] = v.clone();
        }
        b
    };
    let event = |kind: &str, text: &str, quote: &str| json!({"branch":"B1","kind":kind,"proposition":text,"evidence":quote,"previous_question_id":null});
    let ask = |text: &str| json!({"text":text,"branch":"B1","debt":null,"opens_topic":false,"pending_label":null});
    let mut first = with(json!({
        "branch_operations":[{"op":"ADD","reference":"NEW1","proposition":"會檢舉","label":"檢舉","evidence":"會檢舉","supersedes":null}],
        "events":[event("CORE_CLAIM","會檢舉","會檢舉")],
        "progress_class":"NEW_CORE_OR_MAJOR_BREAKTHROUGH",
        "next_question":ask("換作是好朋友，你也會檢舉嗎？")}));
    first["events"][0]["branch"] = json!("NEW1");
    first["next_question"]["branch"] = json!("NEW1");
    let turns = [
        ("我會檢舉", "換作是好朋友，你也會檢舉嗎？", first, true, ""),
        (
            "會",
            "為什麼對朋友也一樣？",
            with(
                json!({"events":[event("PREMISE_CLARIFIED","對朋友也會","會檢舉")],
                "progress_class":"IMPORTANT_CLARIFICATION","next_question":ask("為什麼對朋友也一樣？")}),
            ),
            false,
            "invalid_evidence",
        ),
        (
            "因為公平",
            "公平對你來說是最重要的。",
            with(json!({"events":[event("NEW_REASON","公平","因為公平")],
                "progress_class":"NEW_REASON","next_question":ask("公平是什麼意思？")})),
            false,
            "question_reply_mismatch",
        ),
        (
            "大家標準一樣",
            "標準一樣就夠了嗎？",
            with(
                json!({"events":[event("PREMISE_CLARIFIED","標準一樣","大家標準一樣")],
                "debt_operations":[{"op":"OPEN","branch":"B1","kind":"REASON_MISSING","question":"標準一樣就夠了嗎？",
                    "evidence":"大家標準一樣","source_event":"event:3","critical":false}],
                "progress_class":"IMPORTANT_CLARIFICATION","next_question":ask("標準一樣就夠了嗎？")}),
            ),
            false,
            "unknown_source_event",
        ),
        (
            "我不知道",
            "先停在這裡也可以。",
            with(
                json!({"events":[event("NEW_REASON","編造的理由","因為法律規定")],
                "progress_class":"NEW_REASON"}),
            ),
            false,
            "invalid_evidence",
        ),
    ];
    let mut rows: Vec<Row> = (1..)
        .zip(turns)
        .map(
            |(revision, (student, reply, batch, accepted, reason))| Row {
                revision,
                student_message_id: Uuid::new_v4(),
                ai_message_id: Uuid::new_v4(),
                student: student.into(),
                reply: reply.into(),
                heard: true,
                accepted,
                reason: if accepted {
                    "MODEL_THRESHOLD_REVOKED"
                } else {
                    reason
                }
                .into(),
                batch: Some(Json(batch)),
                original_batch: None,
                initial_reason: None,
                base_revision: None,
                historical: false,
                normalized: false,
            },
        )
        .collect();
    let mut total = Comparison::default();
    compare(
        &mut rows,
        &Default::default(),
        LOCAL_PROMPT_VERSION,
        &mut total,
    )
    .unwrap();
    assert_eq!(
        (total.turns, total.before, total.after),
        (5, 1, 2),
        "{total:#?}"
    );
    assert_eq!((total.lost, total.changed), (0, 0));
    // Borrowed words and a question missing from the reply go to the background; evidence the
    // student never gave is still refused.
    assert_eq!(
        total.rejected_after,
        BTreeMap::from([
            ("invalid_evidence".into(), 2),
            ("question_reply_mismatch".into(), 1)
        ])
    );
}
