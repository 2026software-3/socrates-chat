use serde_json::json;
use socrates_chat_backend::{
    argument_registry::{Registry, TurnEvidence},
    dialogue_scoring::Parameters,
    exploration_events::Batch,
};
use uuid::Uuid;
fn seeded() -> Registry {
    let mut r = Registry::new(Parameters::default()).unwrap();
    r.local_autonomy = true;
    let b = json!({"schema_version":"addc-events-v0.2","relation":"related","branch_operations":[{"op":"ADD","reference":"new","proposition":"Pleasure can justify pulling despite greater casualties","label":"Pleasure","evidence":"pleasure"}],"events":[{"branch":"new","kind":"CORE_CLAIM","proposition":"Pleasure can justify pulling despite greater casualties","evidence":"pleasure","previous_question_id":null}],"debt_operations":[],"progress_class":"NEW_CORE_OR_MAJOR_BREAKTHROUGH","engagement":"answer","next_question":null,"current_topic_status":"open","wrapup_intent":"none","major_change":false,"context_incomplete":false});
    r.apply(
        &Batch::parse(&b).unwrap(),
        TurnEvidence {
            student_id: Uuid::new_v4(),
            student_text: "pleasure",
            reply_text: "Understood.",
            previous_question_heard: true,
        },
    )
    .unwrap();
    r
}
/// 防繞圈（staging 2026-12-10 Haiku 重測）：AI 在同一條線穿插反例，按策略計數會一直歸零。
/// 改為看最近 drill_limit+1 題裡有幾題問同一條線，不分策略；達上限後學生的回答算停滯，提示要求換到別的面向。
#[derive(Clone, Copy, PartialEq)]
enum Answer {
    /// 有內容的回答（模型標重要釐清）
    Substantive,
    /// 語意不明的短答（「嗯」）
    Ambiguous,
}

fn line_turn(r: &mut Registry, question_branch: Option<&str>, n: u32, answer: Answer) {
    line_turn_with(r, question_branch, n, answer, |_| {});
}

fn line_turn_with(
    r: &mut Registry,
    question_branch: Option<&str>,
    n: u32,
    answer: Answer,
    edit: impl FnOnce(&mut serde_json::Value),
) {
    let branch = r.branches[0].id.clone();
    let text = format!("How would you judge it {n}?");
    let (said, evidence) = match answer {
        Answer::Substantive => (format!("because harm {n} matters"), format!("harm {n}")),
        Answer::Ambiguous => ("嗯".to_string(), "嗯".to_string()),
    };
    let (events, progress) = match answer {
        Answer::Substantive => (
            json!([{"branch":branch,"kind":"PREMISE_CLARIFIED","proposition":format!("Harm clarification {n}"),"evidence":evidence,"previous_question_id":null}]),
            "IMPORTANT_CLARIFICATION",
        ),
        Answer::Ambiguous => (json!([]), "NO_PROGRESS"),
    };
    let mut b = json!({"schema_version":"addc-events-v0.2","relation":"related","branch_operations":[],"events":events,"debt_operations":[],"progress_class":progress,"engagement":"answer","next_question":{"text":text,"branch":question_branch,"debt":null,"opens_topic":false,"pending_label":"criterion"},"current_topic_status":"open","wrapup_intent":"none","major_change":false,"context_incomplete":false});
    edit(&mut b);
    r.apply(
        &Batch::parse(&b).unwrap(),
        TurnEvidence {
            student_id: Uuid::new_v4(),
            student_text: &said,
            reply_text: &text,
            previous_question_heard: true,
        },
    )
    .unwrap();
}

fn guard_context(r: &Registry) -> socrates_chat_backend::exploration_store::Context {
    socrates_chat_backend::exploration_store::Context {
        prompt_version: "test".into(),
        registry: r.clone(),
        student_id: Uuid::new_v4(),
        student_text: "because harm matters".into(),
        previous_question_heard: true,
        prompts: socrates_chat_backend::exploration_socratic::prompts::Prompts::built_in(),
    }
}

fn last_line(r: &Registry) -> Option<String> {
    r.recent_lines.last().cloned().flatten()
}

#[test]
fn staying_on_one_line_past_the_limit_counts_as_stagnation() {
    use socrates_chat_backend::{argument_registry::Candidate, exploration_store::loop_guard};
    let mut r = seeded();
    r.parameters.drill_limit = Some(3);
    let branch = r.branches[0].id.clone();
    for n in 1..=3 {
        assert!(loop_guard(&guard_context(&r)).is_none(), "turn {n}");
        line_turn(&mut r, Some(&branch), n, Answer::Substantive);
    }
    assert!(r.drilling_past_limit());
    assert_eq!(r.circling_line(), Some(branch.as_str()));
    let guard =
        loop_guard(&guard_context(&r)).expect("third question on one line raises the guard");
    assert!(guard.contains("LOOP GUARD") && guard.contains("TRANSITION"));
    assert!(guard.contains("3 of your last 4 questions"));
    assert!(guard.contains("Never re-ask"));
    assert!(guard.contains(&format!("{:?}", r.branches[0].label)));

    // 回答同一條線的第三題：即使模型標重要釐清，H 也以無進展計
    let mut unlimited = r.clone();
    unlimited.parameters.drill_limit = None;
    line_turn(&mut r, Some(&branch), 4, Answer::Substantive);
    line_turn(&mut unlimited, Some(&branch), 4, Answer::Substantive);
    assert!(r.scores.h > unlimited.scores.h);
    assert_eq!(
        r.recent_lines.len(),
        4,
        "only the last drill_limit+1 questions are kept"
    );

    // 最近一題不屬於這條線：這一題的回答不算繞圈、不提醒
    let mut moved = r.clone();
    line_turn(&mut moved, None, 5, Answer::Substantive);
    assert!(!moved.drilling_past_limit());
    assert!(loop_guard(&guard_context(&moved)).is_none());

    // 持續停在同一條線：幾回合內 H 到停滯門檻，進入可收斂
    for n in 5..=7 {
        line_turn(&mut r, Some(&branch), n, Answer::Substantive);
    }
    assert!(
        r.scores.h >= r.parameters.stagnation_threshold,
        "{}",
        r.scores.h
    );
    assert_ne!(r.candidate, Candidate::Exploring);
}

fn ask(r: &mut Registry, n: u32, line: Option<&str>) {
    line_turn(r, line, n, Answer::Substantive);
}

/// staging 2026-12-10 漢斯場：AI 被提醒後只到別條線問一題就回來，連續計數歸零，繞圈一直沒被擋下。
/// 改看最近 drill_limit+1 題裡有幾題在同一條線。
#[test]
fn a_brief_detour_to_another_line_does_not_reset_the_loop_count() {
    let mut r = seeded();
    r.parameters.drill_limit = Some(3);
    let branch = r.branches[0].id.clone();
    ask(&mut r, 1, Some(&branch));
    ask(&mut r, 2, Some(&branch));
    ask(&mut r, 3, None);
    assert!(
        !r.drilling_past_limit(),
        "the detour itself is not circling"
    );
    ask(&mut r, 4, Some(&branch));
    assert!(
        r.drilling_past_limit(),
        "3 of the last 4 questions are on one line despite the detour"
    );
    // 兩次換線：最近 4 題只剩 2 題在這條線
    let mut twice = seeded();
    twice.parameters.drill_limit = Some(3);
    let branch = twice.branches[0].id.clone();
    for (n, line) in [
        (1, Some(branch.as_str())),
        (2, None),
        (3, None),
        (4, Some(branch.as_str())),
    ] {
        ask(&mut twice, n, line);
    }
    assert!(!twice.drilling_past_limit());
}

fn revise_on(branch: String) -> impl FnOnce(&mut serde_json::Value) {
    move |b| {
        b["branch_operations"] = json!([{"op":"REVISE","branch":branch,"proposition":"Harm matters more than pleasure","label":"Harm first","evidence":"matters","invalidate_events":[]}]);
    }
}

fn event_on(branch: String, kind: &'static str, n: u32) -> impl FnOnce(&mut serde_json::Value) {
    move |b| {
        b["events"] = json!([{"branch":branch,"kind":kind,"proposition":format!("Turning point {n}"),"evidence":format!("harm {n}"),"previous_question_id":null}]);
        if kind == "CORE_CLAIM" {
            b["progress_class"] = json!("NEW_CORE_OR_MAJOR_BREAKTHROUGH");
        }
    }
}

/// staging 2026-12-10 第六輪：單線對話裡學生改立場（漢斯 T6）、開新的核心主張（電車 T7），
/// 防繞圈計數把這一回合算成停滯，H 反而上升、對話提早收尾。轉折回合不算強制停滯。
#[test]
fn a_turning_point_is_not_forced_into_stagnation_by_the_loop_guard() {
    let mut r = seeded();
    r.parameters.drill_limit = Some(3);
    let branch = r.branches[0].id.clone();
    for n in 1..=3 {
        ask(&mut r, n, Some(&branch));
    }
    assert!(r.drilling_past_limit());
    let h = r.scores.h;
    let after = |gain: f64| r.parameters.next_h_with_gain(h, gain).unwrap();

    let mut plain = r.clone();
    ask(&mut plain, 4, Some(&branch));
    assert!(
        (plain.scores.h - after(0.)).abs() < 1e-9,
        "an ordinary answer while circling still counts as stagnation"
    );

    type Edit = Box<dyn FnOnce(&mut serde_json::Value)>;
    let cases: [(&str, Edit, f64); 3] = [
        ("revise", Box::new(revise_on(branch.clone())), 0.75),
        (
            "core claim",
            Box::new(event_on(branch.clone(), "CORE_CLAIM", 4)),
            1.,
        ),
        (
            "contradiction resolved",
            Box::new(event_on(branch.clone(), "CONTRADICTION_RESOLVED", 4)),
            0.75,
        ),
    ];
    for (name, edit, gain) in cases {
        let mut turned = r.clone();
        line_turn_with(&mut turned, Some(&branch), 4, Answer::Substantive, edit);
        assert!(
            (turned.scores.h - after(gain)).abs() < 1e-9,
            "{name}: h {} expected {}",
            turned.scores.h,
            after(gain)
        );
        assert!(turned.scores.h < plain.scores.h, "{name}");
    }
}

/// 改寫立場後那條線重新計數；新核心主張、解決矛盾不重設（只是這一回合不算停滯）。
#[test]
fn a_revised_stance_restarts_the_loop_count_on_that_line() {
    let mut r = seeded();
    r.parameters.drill_limit = Some(3);
    let branch = r.branches[0].id.clone();
    for n in 1..=3 {
        ask(&mut r, n, Some(&branch));
    }

    let mut core = r.clone();
    line_turn_with(
        &mut core,
        Some(&branch),
        4,
        Answer::Substantive,
        event_on(branch.clone(), "CORE_CLAIM", 4),
    );
    assert!(core.drilling_past_limit(), "a core claim keeps the count");

    line_turn_with(
        &mut r,
        Some(&branch),
        4,
        Answer::Substantive,
        revise_on(branch.clone()),
    );
    assert_eq!(last_line(&r), Some(branch.clone()));
    assert!(
        !r.drilling_past_limit(),
        "questions before the revision no longer count"
    );
    ask(&mut r, 5, Some(&branch));
    assert!(!r.drilling_past_limit());
    ask(&mut r, 6, Some(&branch));
    assert!(
        r.drilling_past_limit(),
        "the revised line is counted afresh"
    );
}

fn opens_topic(b: &mut serde_json::Value) {
    b["next_question"]["opens_topic"] = json!(true);
}

/// staging 2026-12-10 第七輪電車場：AI 換到「主動與不介入」的新面向（TRANSITION、opens_topic），
/// 題目卻綁在原本那條線，防繞圈照算、學生的回答也全記成舊線的新理由。開新面向的題目不算在舊線上。
#[test]
fn a_question_opening_a_new_aspect_does_not_count_on_the_old_line() {
    let mut r = seeded();
    r.parameters.drill_limit = Some(3);
    let branch = r.branches[0].id.clone();
    ask(&mut r, 1, Some(&branch));
    let mut same = r.clone();
    ask(&mut same, 2, Some(&branch));
    ask(&mut same, 3, Some(&branch));
    assert!(same.drilling_past_limit());

    line_turn_with(&mut r, Some(&branch), 2, Answer::Substantive, opens_topic);
    assert_eq!(last_line(&r), None);
    ask(&mut r, 3, Some(&branch));
    assert!(!r.drilling_past_limit());
}

#[test]
fn answering_a_new_aspect_asks_the_model_to_start_a_new_line() {
    use socrates_chat_backend::exploration_store::aspect_guard;
    let mut r = seeded();
    let branch = r.branches[0].id.clone();
    line_turn_with(&mut r, Some(&branch), 1, Answer::Substantive, opens_topic);
    let guard = aspect_guard(&guard_context(&r)).expect("the student is answering a new aspect");
    assert!(guard.contains("NEW ASPECT") && guard.contains("CORE_CLAIM"));
    assert!(guard.contains("\"criterion\""), "{guard}");
    assert!(guard.contains("not as NEW_REASON on an earlier line"));

    let mut ordinary = r.clone();
    ask(&mut ordinary, 2, Some(&branch));
    assert!(aspect_guard(&guard_context(&ordinary)).is_none());

    // 題目綁的是這回合剛開的線：這個面向已經是一條線了
    let mut opened = r.clone();
    line_turn_with(&mut opened, Some("NEW1"), 2, Answer::Substantive, |b| {
        b["branch_operations"] = json!([{"op":"ADD","reference":"NEW1","proposition":"Acting and allowing differ","label":"Acting vs allowing","evidence":"harm 2"}]);
        b["events"] = json!([{"branch":"NEW1","kind":"CORE_CLAIM","proposition":"Acting and allowing differ","evidence":"harm 2","previous_question_id":null}]);
        b["progress_class"] = json!("NEW_CORE_OR_MAJOR_BREAKTHROUGH");
        opens_topic(b);
    });
    assert_eq!(opened.branches.len(), 2);
    assert!(aspect_guard(&guard_context(&opened)).is_none());
}

#[test]
fn superseded_lines_stay_visible_to_the_model_only_for_comparison() {
    use socrates_chat_backend::exploration_store::prompt;
    let mut r = seeded();
    assert!(!prompt(&guard_context(&r), "zh-TW").contains("superseded_lines_read_only"));
    r.branches[0].status = "superseded".into();
    r.branches[0].superseded_by = Some("later".into());
    let text = prompt(&guard_context(&r), "zh-TW");
    assert!(text.contains("superseded_lines_read_only"));
    assert!(text.contains(&r.branches[0].proposition));
    assert!(text.contains("\"replaced_by\":\"later\""));
    assert!(text.contains("supersedes nullable"));
}

/// staging 2026-12-10 漢斯場：學生回答了綁定待答問題的題目，模型只記釐清事件、沒有送 RESOLVE，
/// 債務一直開著，AI 被提醒換線時就回頭重問（同一題問了三、四次）。
#[test]
fn an_answered_bound_question_is_settled_by_the_server() {
    use socrates_chat_backend::{
        argument_registry::{Debt, PendingQuestion},
        exploration_events::DebtType,
    };
    let base = {
        let mut r = seeded();
        let branch = r.branches[0].id.clone();
        r.debts.push(Debt {
            id: "debt-key".into(),
            branch: branch.clone(),
            kind: DebtType::NewTopicUnclarified,
            question: "Is the key taking things or ignoring lives?".into(),
            source_event_id: r.events[0].id.clone(),
            status: "open".into(),
            evidence: "pleasure".into(),
            critical: false,
            weight_version: r.parameters.version.clone(),
        });
        r.pending_question = Some(PendingQuestion {
            id: "q-key".into(),
            text: "Is the key taking things or ignoring lives?".into(),
            branch: Some(branch),
            opens_topic: false,
            debt: Some("debt-key".into()),
            pending_label: None,
        });
        r.recompute().unwrap();
        r
    };
    let branch = base.branches[0].id.clone();
    let status = |r: &Registry| {
        r.debts
            .iter()
            .find(|d| d.id == "debt-key")
            .unwrap()
            .status
            .clone()
    };

    let mut settled = base.clone();
    settled.parameters.settle_answered = true;
    let mut kept = base.clone();
    line_turn(&mut settled, Some(&branch), 1, Answer::Substantive);
    line_turn(&mut kept, Some(&branch), 1, Answer::Substantive);
    assert_eq!(status(&settled), "resolved");
    assert!(settled.scores.d < kept.scores.d, "settled debt leaves D");
    assert_eq!(status(&kept), "open", "off by default");

    // 語意不明的短答不算回答了這一題
    let mut mumbled = base.clone();
    mumbled.parameters.settle_answered = true;
    line_turn(&mut mumbled, Some(&branch), 1, Answer::Ambiguous);
    assert_eq!(status(&mumbled), "open");
}

#[test]
fn closing_rules_are_added_only_when_the_discussion_may_end() {
    use socrates_chat_backend::{argument_registry::Candidate, exploration_store::closing_guard};
    let mut r = seeded();
    r.candidate = Candidate::ConvergeReady;
    assert!(
        closing_guard(&guard_context(&r)).is_none(),
        "off by default"
    );
    r.parameters.faithful_closing = true;
    let closing = closing_guard(&guard_context(&r)).expect("pending closure adds the rules");
    assert!(closing.contains("CLOSING RULES"));
    assert!(closing.contains("respond to the student's latest message"));
    assert!(closing.contains("never add conclusions"));
    r.candidate = Candidate::Exploring;
    assert!(closing_guard(&guard_context(&r)).is_none());
    r.candidate = Candidate::ConvergeReady;
    r.local_autonomy = false;
    assert!(closing_guard(&guard_context(&r)).is_none());
}

#[test]
fn a_short_ambiguous_answer_on_a_saturated_line_still_counts_as_stagnation() {
    let mut r = seeded();
    r.parameters.drill_limit = Some(2);
    let branch = r.branches[0].id.clone();
    for n in 1..=2 {
        line_turn(&mut r, Some(&branch), n, Answer::Substantive);
    }
    let h = r.scores.h;
    line_turn(&mut r, Some(&branch), 3, Answer::Ambiguous);
    assert!(
        r.scores.h > h,
        "a mumble on an exhausted line is stagnation, not a missing observation"
    );
}

#[test]
fn loop_parameters_are_off_by_default_and_absent_from_serialized_state() {
    let p = Parameters::default();
    assert_eq!(p.drill_limit, None);
    assert_eq!(p.ambiguous_limit, None);
    assert!(!p.settle_answered && !p.faithful_closing);
    let value = serde_json::to_value(&p).unwrap();
    for field in [
        "drill_limit",
        "ambiguous_limit",
        "settle_answered",
        "faithful_closing",
    ] {
        assert!(value.get(field).is_none(), "{field}");
    }
    let value = serde_json::to_value(seeded()).unwrap();
    assert!(value.get("recent_lines").is_none());
    for bad in [0, 1, 11] {
        let p = Parameters {
            drill_limit: Some(bad),
            ..Parameters::default()
        };
        assert!(p.validate().is_err(), "drill_limit {bad}");
    }
    for bad in [0, 11] {
        let p = Parameters {
            ambiguous_limit: Some(bad),
            ..Parameters::default()
        };
        assert!(p.validate().is_err(), "ambiguous_limit {bad}");
    }
}

/// 新版蘇格拉底提示（2026-12-20）把防繞圈寫在「這回合」一段：伺服器不再另外附加，提示裡有同樣的資訊，
/// 而且學生剛露出的矛盾仍優先。舊版對話照舊附加。
#[test]
fn the_socratic_prompt_carries_the_loop_guard_itself() {
    use socrates_chat_backend::exploration_store::{
        LOCAL_PROMPT_VERSION, local_prompt, loop_guard,
    };
    let mut r = seeded();
    r.parameters.drill_limit = Some(3);
    let branch = r.branches[0].id.clone();
    for n in 1..=3 {
        line_turn(&mut r, Some(&branch), n, Answer::Substantive);
    }
    assert_eq!(r.circling_line(), Some(branch.as_str()));
    let mut context = guard_context(&r);
    assert!(
        loop_guard(&context).is_some(),
        "legacy conversations keep the appended guard"
    );
    context.prompt_version = LOCAL_PROMPT_VERSION.into();
    assert!(loop_guard(&context).is_none());
    let prompt = local_prompt(&context, "Synthetic topic", "en");
    assert!(
        prompt.contains("Loop guard: 3 of your last 4 questions"),
        "{prompt}"
    );
    assert!(prompt.contains(&format!("{:?}", r.branches[0].label)));
    assert!(prompt.contains("move 1 still comes first"));
    assert!(!prompt.contains("LOOP GUARD (server)"));
}

/// 只有伺服器這回合可能收尾時，才允許不提問的收尾回覆；否則一定要以一個問題結尾
/// （staging 2026-12-19 學生被「了解，……」的無問句回覆卡住，只好問「不問我問題？」）。
#[test]
fn the_socratic_prompt_only_allows_a_questionless_reply_when_the_server_may_close() {
    use socrates_chat_backend::{
        argument_registry::Candidate,
        exploration_store::{LOCAL_PROMPT_VERSION, closing_guard, local_prompt},
    };
    let mut r = seeded();
    r.parameters.faithful_closing = true;
    r.candidate = Candidate::Exploring;
    let mut context = guard_context(&r);
    context.prompt_version = LOCAL_PROMPT_VERSION.into();
    let open = local_prompt(&context, "Synthetic topic", "zh-TW");
    assert!(open.contains("End your reply with exactly one question"));
    assert!(!open.contains("close this turn by default"));
    context.registry.candidate = Candidate::ConvergeReady;
    let closing = local_prompt(&context, "Synthetic topic", "zh-TW");
    assert!(closing.contains("close this turn by default"));
    assert!(closing.contains("restate only what the student actually said"));
    assert!(
        closing.contains("retrace the main line of the whole discussion"),
        "the closing reply reviews the whole discussion, not just the last exchange"
    );
    assert!(!closing.contains("End your reply with exactly one question"));
    assert!(
        closing_guard(&context).is_none(),
        "the closing rules are already in the prompt"
    );
    for prompt in [&open, &closing] {
        assert!(
            prompt.contains("「結束討論」"),
            "the stop-request rule is always present"
        );
    }
}

/// 帳本用這回合的短代號（不出現 UUID），每個未答問題附上能結清它的事件種類；結構化傳輸換掉分隔標記的格式段。
#[test]
fn the_socratic_prompt_uses_turn_local_references_and_a_swappable_format() {
    use socrates_chat_backend::{
        exploration_socratic::STRUCTURED_FORMAT,
        exploration_store::{LOCAL_PROMPT_VERSION, local_prompt, structured_transport},
        exploration_structured::STREAM_SCHEMA_NAME,
    };
    let r = seeded();
    let mut context = guard_context(&r);
    context.prompt_version = LOCAL_PROMPT_VERSION.into();
    let prompt = local_prompt(&context, "Synthetic topic", "es");
    assert!(prompt.contains("\"id\":\"B1\""), "{prompt}");
    assert!(
        !prompt.contains(&r.branches[0].id),
        "no UUIDs in the prompt"
    );
    assert!(prompt.contains("<<<META>>>"));
    let structured = structured_transport(&prompt);
    assert!(!structured.contains("<<<META>>>"), "{structured}");
    assert!(structured.contains(STRUCTURED_FORMAT));
    assert!(structured.ends_with(&format!("Transport: {STREAM_SCHEMA_NAME}")));
    assert!(structured.contains("LEDGER (data)"));
}

/// 伺服器說這回合可以收尾、模型也照做（不提問、標已釐清），但學生這則訊息的新證據讓評分退回探索時，
/// 新版提示的對話照已送出的收尾回覆結束；否則學生會收到一則沒有問題、對話又沒結束的回覆
/// （離線模擬 2026-12-20：12 場裡 7 回合這樣卡住）。舊版提示的對話與沒被允許收尾的回合不變。
#[test]
fn a_close_the_server_offered_ends_the_discussion_even_if_new_evidence_revokes_readiness() {
    use socrates_chat_backend::{
        argument_registry::Candidate,
        exploration_store::{LOCAL_PROMPT_VERSION, honor_offered_close},
    };
    let r = seeded();
    let branch = r.branches[0].id.clone();
    let close = Batch::parse(&json!({"schema_version":"addc-events-v0.2","relation":"related","branch_operations":[],"events":[{"branch":branch,"kind":"NEW_REASON","proposition":"Pleasure matters to people","evidence":"because harm matters","previous_question_id":null}],"debt_operations":[],"progress_class":"NEW_REASON","engagement":"answer","next_question":null,"current_topic_status":"clarified","wrapup_intent":"none","major_change":false,"context_incomplete":false})).unwrap();
    let mut asks = close.clone();
    asks.next_question = Batch::parse(&json!({"schema_version":"addc-events-v0.2","relation":"related","branch_operations":[],"events":[],"debt_operations":[],"progress_class":"NO_PROGRESS","engagement":"answer","next_question":{"text":"Why?","branch":null,"debt":null,"opens_topic":false,"pending_label":null},"current_topic_status":"open","wrapup_intent":"none","major_change":false,"context_incomplete":false})).unwrap().next_question;
    let run = |version: &str, offered: Candidate, batch: &Batch| {
        let mut context = guard_context(&r);
        context.prompt_version = version.into();
        context.registry.candidate = offered;
        let mut after = context.registry.clone();
        let mut evaluation = after
            .apply(
                batch,
                TurnEvidence {
                    student_id: context.student_id,
                    student_text: &context.student_text,
                    reply_text: if batch.next_question.is_some() {
                        "You weigh harm. Why?"
                    } else {
                        "You weigh harm."
                    },
                    previous_question_heard: true,
                },
            )
            .unwrap();
        // 新證據讓分數掉回門檻以下
        after.candidate = Candidate::Exploring;
        evaluation.candidate = Candidate::Exploring;
        evaluation.reason = "MODEL_THRESHOLD_REVOKED".into();
        honor_offered_close(&context, batch, &mut after, &mut evaluation);
        (after.candidate, evaluation)
    };
    let (candidate, evaluation) = run(LOCAL_PROMPT_VERSION, Candidate::ConvergeReady, &close);
    assert_eq!(candidate, Candidate::WrappingUp);
    assert_eq!(evaluation.candidate, Candidate::WrappingUp);
    assert_eq!(evaluation.reason, "OFFERED_CLOSE_TAKEN");
    assert_eq!(
        run(LOCAL_PROMPT_VERSION, Candidate::Exploring, &close).0,
        Candidate::Exploring,
        "a close the server did not offer is not honored"
    );
    assert_eq!(
        run(LOCAL_PROMPT_VERSION, Candidate::ConvergeReady, &asks).0,
        Candidate::Exploring,
        "a reply that asks a question keeps the discussion going"
    );
    let mut opens = close.clone();
    opens.debt_operations = Batch::parse(&json!({"schema_version":"addc-events-v0.2","relation":"related","branch_operations":[],"events":[{"branch":branch,"kind":"NEW_REASON","proposition":"Pleasure matters to people","evidence":"because harm matters","previous_question_id":null}],"debt_operations":[{"op":"OPEN","branch":branch,"kind":"PREMISE_UNCONFIRMED","question":"What supports it?","evidence":"because harm matters","source_event":"event:0","critical":false}],"progress_class":"NEW_REASON","engagement":"answer","next_question":null,"current_topic_status":"clarified","wrapup_intent":"none","major_change":false,"context_incomplete":false})).unwrap().debt_operations;
    assert_eq!(
        run(LOCAL_PROMPT_VERSION, Candidate::ConvergeReady, &opens).0,
        Candidate::Exploring,
        "a debt opened this turn still revokes the close"
    );
    assert_eq!(
        run("addc-local-v0.2.11", Candidate::ConvergeReady, &close).0,
        Candidate::Exploring,
        "legacy conversations keep their original scoring"
    );
}
