//! staging 語意策略開／關 A/B（#801）：分組設定、逐場固定分組、兩組基底提示詞一致、既有對話不受影響。合成資料。
mod common;
use axum::http::StatusCode;
use common::*;
use serde_json::{Value, json};
use socrates_chat_backend::{
    argument_registry::{Registry, TurnEvidence},
    config::{StrategyMode, strategy_mode},
    dialogue_scoring::Parameters,
    exploration_events::Batch,
    exploration_store::{self as store, Context},
    exploration_strategy::{self as strategy, Arm, Policy},
};
use sqlx::{PgPool, types::Json};
use uuid::Uuid;

#[test]
fn ab_mode_is_only_accepted_with_the_dynamic_experiment_and_a_valid_share() {
    assert_eq!(
        strategy_mode(None, None, false).unwrap(),
        StrategyMode::Disabled
    );
    assert_eq!(
        strategy_mode(Some("disabled"), None, true).unwrap(),
        StrategyMode::Disabled
    );
    assert_eq!(
        strategy_mode(Some("semantic"), None, true).unwrap(),
        StrategyMode::Semantic
    );
    assert_eq!(
        strategy_mode(Some("ab"), None, true).unwrap(),
        StrategyMode::Ab {
            semantic_percent: 50
        },
        "an unset share splits half and half"
    );
    assert_eq!(
        strategy_mode(Some("ab"), Some("30"), true).unwrap(),
        StrategyMode::Ab {
            semantic_percent: 30
        }
    );
    let error = strategy_mode(Some("ab"), None, false).unwrap_err().0;
    assert!(
        error.contains("EXPLORATION_STRATEGY_MODE=ab") && error.contains("dynamic-experiment"),
        "{error}"
    );
    assert!(strategy_mode(Some("semantic"), None, false).is_err());
    for bad in ["0", "100", "-1", "half", ""] {
        let error = strategy_mode(Some("ab"), Some(bad), true).unwrap_err().0;
        assert!(
            error.contains("EXPLORATION_STRATEGY_AB_SEMANTIC_PERCENT"),
            "{bad}: {error}"
        );
    }
    let error = strategy_mode(Some("semantic"), Some("30"), true)
        .unwrap_err()
        .0;
    assert!(
        error.contains("only applies to EXPLORATION_STRATEGY_MODE=ab"),
        "{error}"
    );
    assert!(strategy_mode(None, Some("30"), true).is_err());
    assert!(strategy_mode(Some("Semantic"), None, true).is_err());
}

/// 分組只看對話 ID（資料庫 gen_random_uuid 產生，是隨機的）：不靠共享狀態，同時開的一批對話也不會互相影響，
/// 事後可由 ID 重算。
#[test]
fn assignment_depends_only_on_the_conversation_id_and_share() {
    let arm = |n: u128, percent| strategy::assign(Uuid::from_u128(n), percent).arm;
    assert_eq!(arm(0, 50), Arm::Semantic);
    assert_eq!(arm(49, 50), Arm::Semantic);
    assert_eq!(arm(50, 50), Arm::Control);
    assert_eq!(arm(99, 50), Arm::Control);
    assert_eq!(arm(100, 50), Arm::Semantic);
    assert_eq!(arm(29, 30), Arm::Semantic);
    assert_eq!(arm(30, 30), Arm::Control);
    let a = strategy::assign(Uuid::from_u128(7), 30);
    assert_eq!(a, strategy::assign(Uuid::from_u128(7), 30));
    assert_eq!(a.semantic_percent, 30);
    assert_eq!(
        serde_json::to_value(&a).unwrap(),
        json!({"arm":"semantic","semantic_percent":30})
    );
}

fn base_batch() -> Value {
    json!({"schema_version":"addc-events-v0.2","relation":"related","branch_operations":[],"events":[],"debt_operations":[],"progress_class":"NO_PROGRESS","engagement":"answer","next_question":null,"current_topic_status":"clarified","wrapup_intent":"none","major_change":false,"context_incomplete":false})
}

/// 兩條線，待答問題在後開的那條：舊版策略的基底會把帳本重新排序，所以兩組的基底不一樣。
fn two_line_registry() -> Registry {
    let mut b = base_batch();
    b["branch_operations"] = json!([{"op":"ADD","reference":"a","proposition":"Prefer pulling","label":"Preference","evidence":"prefer"}]);
    b["events"] = json!([{"branch":"a","kind":"CORE_CLAIM","proposition":"Prefer pulling","evidence":"prefer","previous_question_id":null}]);
    b["debt_operations"] = json!([{"op":"OPEN","branch":"a","kind":"REASON_MISSING","question":"Why prefer pulling?","evidence":"prefer","source_event":"event:0","critical":true}]);
    b["next_question"] = json!({"text":"Why?","branch":"a","debt":"debt:0","opens_topic":false,"pending_label":null});
    b["current_topic_status"] = json!("open");
    b["progress_class"] = json!("NEW_CORE_OR_MAJOR_BREAKTHROUGH");
    let mut r = Registry::new(Parameters {
        validated_evidence_updates: true,
        ..Default::default()
    })
    .unwrap();
    r.local_autonomy = true;
    r.apply(
        &Batch::parse(&b).unwrap(),
        TurnEvidence {
            student_id: Uuid::new_v4(),
            student_text: "prefer",
            reply_text: "Why?",
            previous_question_heard: true,
        },
    )
    .unwrap();
    let mut second = r.branches[0].clone();
    second.id = "synthetic-second-line".into();
    second.label = "Fairness".into();
    second.proposition = "Fairness matters".into();
    second.created_order = r.branches[0].created_order + 1;
    r.branches.push(second);
    r.pending_question.as_mut().unwrap().branch = Some("synthetic-second-line".into());
    r
}

fn context(registry: Registry, prompt_version: &str) -> Context {
    Context {
        registry,
        prompt_version: prompt_version.into(),
        student_id: Uuid::new_v4(),
        student_text: "prefer".into(),
        previous_question_heard: true,
    }
}

/// 拿掉策略層（含頭尾標記）。標記之外的文字必須和對照組逐字相同。
/// v3 起系統提示與每回合的提醒各有一段。
fn without_layer(prompt: &str) -> String {
    let once = without_first_layer(prompt);
    if once.contains(strategy::LAYER_START) {
        return without_layer(&once);
    }
    once
}

fn without_first_layer(prompt: &str) -> String {
    let start = prompt
        .find(strategy::LAYER_START)
        .unwrap_or_else(|| panic!("strategy layer start missing: {prompt}"));
    let end = prompt[start..]
        .find(strategy::LAYER_END)
        .unwrap_or_else(|| panic!("strategy layer end missing: {prompt}"))
        + start
        + strategy::LAYER_END.len();
    format!("{}{}", &prompt[..start], &prompt[end..])
}

#[test]
fn strategy_prompt_minus_its_layer_is_the_control_prompt() {
    let registry = two_line_registry();
    let control = context(registry.clone(), store::LOCAL_PROMPT_VERSION);
    let mut semantic_registry = registry;
    semantic_registry.strategy = Some(strategy::State::new(Policy::default()));
    let semantic = context(semantic_registry, strategy::PROMPT_VERSION);
    assert_ne!(strategy::PROMPT_VERSION, strategy::LEGACY_PROMPT_VERSION);
    for language in ["zh-TW", "en", "es"] {
        let c = store::local_prompt(&control, "Synthetic topic", language);
        let s = store::local_prompt(&semantic, "Synthetic topic", language);
        assert!(c.contains("is not a request to end"), "{language}");
        assert!(s.contains("PHASE_A_SEMANTIC_STRATEGY"), "{language}");
        assert!(
            s.contains(&format!(
                "{} {}",
                strategy::LAYER_START,
                strategy::PROMPT_VERSION
            )),
            "the layer records which strategy version it is"
        );
        assert_eq!(without_layer(&s), c, "{language}");
    }
}

/// 舊版策略對話（v0.3.0）照舊：版本標頭、帳本排序與歷史截斷都不變，也不會突然多出結束規則。
#[test]
fn legacy_strategy_conversations_keep_their_original_prompt() {
    let mut registry = two_line_registry();
    registry.strategy = Some(strategy::State::new(Policy::default()));
    let legacy = context(registry, strategy::LEGACY_PROMPT_VERSION);
    let prompt = store::local_prompt(&legacy, "Synthetic topic", "zh-TW");
    assert!(
        prompt.starts_with(strategy::LEGACY_PROMPT_VERSION),
        "{prompt}"
    );
    assert!(prompt.contains("PHASE_A_SEMANTIC_STRATEGY"));
    assert!(!prompt.contains("「結束討論」"));
    assert!(!prompt.contains(strategy::LAYER_START));
    assert!(strategy::bounds_history(strategy::LEGACY_PROMPT_VERSION));
    assert!(
        !strategy::bounds_history(strategy::PROMPT_VERSION),
        "the A/B strategy arm sees the same history as the control arm"
    );
    assert!(strategy::is_prompt_version(strategy::LEGACY_PROMPT_VERSION));
    assert!(strategy::is_prompt_version(strategy::PROMPT_VERSION));
    assert!(!strategy::is_prompt_version(store::LOCAL_PROMPT_VERSION));
}

/// v0.2.11 的提問規則（2026-12-20 上午）與 v0.2.10 的承接開場：只留在改版前建立的對話。
const OPEN_QUESTION_RULES: [&str; 4] = [
    "Do not open by restating or summarizing what the student just said",
    "No yes/no questions",
    "no forced 'A or B' choices",
    "Build counterexamples and hypotheticals out of the student's own principle",
];
const ACKNOWLEDGE_OPENER: &str = "briefly acknowledge the student's actual position";
/// 蘇格拉底提示 v1～v3 選問題的規則：依序取第一個符合的做法、矛盾解決前不換話題。v4 改寫了這兩段。
const FIRST_MOVE_RULES: [&str; 2] = [
    "take the FIRST move below that applies",
    "never change the subject while it is open",
];
/// 新版蘇格拉底提示（`addc-socratic-v1` 起）才有的段落。
const SOCRATIC_SECTIONS: [&str; 4] = [
    "HOW TO CHOOSE THIS TURN'S QUESTION",
    "Never ask the student to design policies, procedures or concrete measures",
    "THIS TURN (decided by the server)",
    "RECORDING THE STUDENT'S REASONING",
];

/// 新對話（對照組與策略組、三種語言）都用新版蘇格拉底提示，不再有承接開場。
#[test]
fn new_conversations_use_the_socratic_prompt() {
    assert_eq!(store::LOCAL_PROMPT_VERSION, "addc-socratic-v4");
    assert_eq!(strategy::PROMPT_VERSION, "addc-socratic-v4-phase-a");
    let registry = two_line_registry();
    let control = context(registry.clone(), store::LOCAL_PROMPT_VERSION);
    let mut semantic_registry = registry;
    semantic_registry.strategy = Some(strategy::State::new(Policy::default()));
    let semantic = context(semantic_registry, strategy::PROMPT_VERSION);
    for (language, name) in [
        ("zh-TW", "Traditional Chinese (Taiwan)"),
        ("en", "English"),
        ("es", "Spanish (Spain)"),
    ] {
        let c = store::local_prompt(&control, "Synthetic topic", language);
        let s = store::local_prompt(&semantic, "Synthetic topic", language);
        assert!(c.starts_with(store::LOCAL_PROMPT_VERSION), "{c}");
        assert!(c.contains(&format!("Reply in {name}.")), "{language}");
        for prompt in [&c, &s] {
            for section in SOCRATIC_SECTIONS {
                assert!(prompt.contains(section), "{language}: missing {section:?}");
            }
            assert!(!prompt.contains(ACKNOWLEDGE_OPENER), "{language}");
            assert!(!prompt.contains("Acknowledge the student's proposed reason"));
            for rule in FIRST_MOVE_RULES {
                assert!(
                    !prompt.contains(rule),
                    "{language}: {rule:?} leaked into v4"
                );
            }
        }
        assert_eq!(
            without_layer(&s),
            c,
            "{language}: the arms differ only by the layer"
        );
    }
}

/// v2 = v1 文字套用 `V2_EDITS`（新原則先對照先前立場、不重用情境、問句框架不連續、收尾回顧主線、新面向接續）。
/// 每條原文在 v1 恰好出現一次，探索中與可收尾兩種回合都逐字對得上；v1 建立的對話（含策略組）照 v1 文字。
#[test]
fn socratic_v2_is_v1_with_the_listed_edits_and_v1_conversations_keep_v1_text() {
    use socrates_chat_backend::{argument_registry::Candidate, exploration_socratic::V2_EDITS};
    assert_eq!(store::SOCRATIC_V1_LOCAL_PROMPT_VERSION, "addc-socratic-v1");
    assert_eq!(
        strategy::SOCRATIC_V1_PROMPT_VERSION,
        "addc-socratic-v1-phase-a"
    );
    for candidate in [Candidate::Exploring, Candidate::ConvergeReady] {
        let mut registry = two_line_registry();
        registry.parameters.faithful_closing = true;
        registry.candidate = candidate;
        let mut semantic_registry = registry.clone();
        semantic_registry.strategy = Some(strategy::State::new(Policy::default()));
        let v1 = context(registry.clone(), store::SOCRATIC_V1_LOCAL_PROMPT_VERSION);
        let v2 = context(registry, store::SOCRATIC_V2_LOCAL_PROMPT_VERSION);
        let v1_semantic = context(semantic_registry, strategy::SOCRATIC_V1_PROMPT_VERSION);
        for language in ["zh-TW", "en", "es"] {
            let a = store::local_prompt(&v1, "Synthetic topic", language);
            let b = store::local_prompt(&v2, "Synthetic topic", language);
            let a_s = store::local_prompt(&v1_semantic, "Synthetic topic", language);
            assert!(a.starts_with("addc-socratic-v1\n"), "{a}");
            assert!(b.starts_with("addc-socratic-v2\n"), "{b}");
            assert_eq!(
                without_layer(&a_s),
                a,
                "{language}: v1-phase-a still wraps v1"
            );
            for section in SOCRATIC_SECTIONS.iter().chain(&FIRST_MOVE_RULES) {
                assert!(a.contains(section), "{language}: v1 misses {section:?}");
            }
            let mut expected = a.replacen("addc-socratic-v1\n", "addc-socratic-v2\n", 1);
            for (old, new) in V2_EDITS {
                let closing_only = old.starts_with("Then restate");
                if closing_only && candidate == Candidate::Exploring {
                    assert!(!a.contains(old), "{language}: closing text while exploring");
                    continue;
                }
                assert_eq!(
                    a.matches(old).count(),
                    1,
                    "{language} {candidate:?}: {old:?}"
                );
                assert!(
                    !a_s.contains(new),
                    "{language}: v2 text leaked into v1-phase-a"
                );
                expected = expected.replacen(old, new, 1);
            }
            assert_eq!(
                b, expected,
                "{language} {candidate:?}: v2 is v1 plus V2_EDITS"
            );
        }
    }
}

/// v4 只換「怎麼選問題」與「怎麼寫回覆」兩段，其餘（角色、帳本協定、這回合的指示、輸出格式）和 v3 逐字相同；
/// v3 建立的對話（含策略組）照 v3 文字。
#[test]
fn socratic_v4_only_rewrites_the_question_and_reply_rules_and_v3_conversations_keep_v3_text() {
    use socrates_chat_backend::argument_registry::Candidate;
    const RULES_START: &str = "HOW TO CHOOSE THIS TURN'S QUESTION\n";
    const RULES_END: &str = "\n\nTHIS TURN AND THE LEDGER\n";
    let split = |prompt: &str| {
        let (head, rest) = prompt.split_once(RULES_START).expect("rules start");
        let (rules, tail) = rest.split_once(RULES_END).expect("rules end");
        (head.to_owned(), rules.to_owned(), tail.to_owned())
    };
    assert_eq!(store::SOCRATIC_V3_LOCAL_PROMPT_VERSION, "addc-socratic-v3");
    assert_eq!(
        strategy::SOCRATIC_V3_PROMPT_VERSION,
        "addc-socratic-v3-phase-a"
    );
    for candidate in [Candidate::Exploring, Candidate::ConvergeReady] {
        let mut registry = two_line_registry();
        registry.candidate = candidate;
        let mut semantic_registry = registry.clone();
        semantic_registry.strategy = Some(strategy::State::new(Policy::default()));
        let v3 = context(registry.clone(), store::SOCRATIC_V3_LOCAL_PROMPT_VERSION);
        let v4 = context(registry, store::LOCAL_PROMPT_VERSION);
        let v3_semantic = context(semantic_registry, strategy::SOCRATIC_V3_PROMPT_VERSION);
        for language in ["zh-TW", "en", "es"] {
            let old = store::local_prompt(&v3, "Synthetic topic", language);
            let new = store::local_prompt(&v4, "Synthetic topic", language);
            let old_semantic = store::local_prompt(&v3_semantic, "Synthetic topic", language);
            assert!(old.starts_with("addc-socratic-v3\n"), "{old}");
            assert!(new.starts_with("addc-socratic-v4\n"), "{new}");
            assert_eq!(
                without_layer(&old_semantic),
                old,
                "{language}: v3-phase-a still wraps v3"
            );
            let (old_head, old_rules, old_tail) = split(&old);
            let (new_head, new_rules, new_tail) = split(&new);
            assert_eq!(
                old_head.replacen("addc-socratic-v3", "addc-socratic-v4", 1),
                new_head
            );
            assert_eq!(old_tail, new_tail, "{language} {candidate:?}");
            for rule in FIRST_MOVE_RULES {
                assert!(old_rules.contains(rule), "{language}: v3 misses {rule:?}");
            }
            // 安全優先；矛盾仍然必問，但同一處最多兩次；學生沒話說時告訴他可以結束
            for rule in [
                "HOW TO WRITE THE REPLY\n",
                "Safety comes before every other rule",
                "always use move 1",
                "Ask about the same point at most twice",
                "the end button named in THIS TURN",
            ] {
                assert!(new_rules.contains(rule), "{language}: v4 misses {rule:?}");
            }
        }
    }
}

/// v3：每回合變動的東西（能不能收尾、帳本、策略狀態）都在提醒裡，系統提示與先前的對話逐字不變，
/// 供應商的提示快取才涵蓋得到。v2 把這些夾在系統提示中間，快取只到那裡為止。
#[test]
fn v3_keeps_everything_before_the_latest_student_message_identical_across_turns() {
    use socrates_chat_backend::{
        ai::{AiRequest, ChatRole, ChatTurn},
        argument_registry::Candidate,
        chat::dimension_dialogue::note_tag,
        exploration_socratic::V3_RECORDING_EDITS,
    };
    let turn = |role, text: &str| ChatTurn {
        role,
        content: text.into(),
    };
    let first = vec![turn(
        ChatRole::User,
        "我認為應該公平分配，因為每個人都需要水。",
    )];
    let mut second = first.clone();
    second.push(turn(ChatRole::Assistant, "什麼樣的分配才算公平？"));
    second.push(turn(ChatRole::User, "照需要的多少來分。"));
    // 供應商看到的順序：系統提示，再來是逐則訊息
    let flat = |r: &AiRequest| {
        let mut text = r.system.clone();
        for m in &r.messages {
            text.push_str(&format!("\n{:?}: {}", m.role, m.content));
        }
        text
    };
    let shared = |a: &str, b: &str| a.chars().zip(b.chars()).take_while(|(x, y)| x == y).count();
    let id = Uuid::from_u128(1);
    let mut coverage = Vec::new();
    for (arm, versions) in [
        (
            false,
            [
                store::SOCRATIC_V2_LOCAL_PROMPT_VERSION,
                store::LOCAL_PROMPT_VERSION,
            ],
        ),
        (
            true,
            [
                strategy::SOCRATIC_V2_PROMPT_VERSION,
                strategy::PROMPT_VERSION,
            ],
        ),
    ] {
        for version in versions {
            let build = |registry: Registry, messages: &[ChatTurn]| {
                let mut c = context(registry, version);
                c.registry.strategy = arm.then(|| strategy::State::new(Policy::default()));
                let parts = store::local_prompt_parts(&c, "Synthetic topic", "zh-TW");
                let mut req = AiRequest {
                    system: store::structured_transport(&parts.system),
                    messages: messages.to_vec(),
                };
                if let Some(state) = &parts.turn_state {
                    store::attach_turn_state(&mut req, state, &note_tag(id, messages));
                }
                req
            };
            let mut opening = Registry::new(Parameters::default()).unwrap();
            opening.local_autonomy = true;
            let mut later = two_line_registry();
            later.parameters = opening.parameters.clone();
            later.candidate = Candidate::ConvergeReady;
            let (a, b) = (build(opening, &first), build(later, &second));
            let common = shared(&flat(&a), &flat(&b));
            let total = flat(&b).chars().count();
            eprintln!("{version}: shared prefix {common} of {total} chars");
            coverage.push(common as f64 / total as f64);
            if version == versions[1] {
                assert_eq!(a.system, b.system, "{version}: system prompt changed");
                assert!(
                    common >= a.system.chars().count() + first[0].content.chars().count(),
                    "{version}: the earlier student message is part of the shared prefix"
                );
                let last = &b.messages.last().unwrap().content;
                assert!(last.starts_with(&second[2].content), "{last}");
                assert!(last.contains("close this turn by default"), "{last}");
                assert!(last.contains("LEDGER (data)"), "{last}");
                assert!(!b.system.contains("LEDGER (data)\n"));
                assert_eq!(last.contains("STRATEGY STATE (data)"), arm);
                for (old, new) in V3_RECORDING_EDITS {
                    assert!(!b.system.contains(old), "{old}");
                    assert_eq!(b.system.matches(new).count(), 1, "{new}");
                }
            } else {
                assert_ne!(a.system, b.system, "{version} carries the state itself");
                for (old, _) in V3_RECORDING_EDITS {
                    assert_eq!(b.system.matches(old).count(), 1, "{old}");
                }
            }
        }
    }
    assert!(coverage[1] > coverage[0] && coverage[3] > coverage[2]);
}

/// 通用策略層不寫死某個題目，也不要模型問二選一；舊版對話的文字不變。
#[test]
fn the_v3_strategy_rules_name_no_particular_topic_for_ambiguity() {
    let mut registry = two_line_registry();
    registry.strategy = Some(strategy::State::new(Policy::default()));
    let v3 = context(registry.clone(), strategy::PROMPT_VERSION);
    let v2 = context(registry, strategy::SOCRATIC_V2_PROMPT_VERSION);
    let v3 = store::local_prompt(&v3, "Synthetic topic", "en");
    let v2 = store::local_prompt(&v2, "Synthetic topic", "en");
    let (old, new) = strategy::AMBIGUITY_EDIT;
    assert!(v2.contains(old) && !v2.contains(new));
    assert!(v3.contains(new) && !v3.contains(old));
}

/// v3 兩組都由伺服器把事件連到待答問題，模型填什麼都不影響；v2 對照組仍由模型填。
#[test]
fn v3_binds_the_pending_question_in_both_arms() {
    let registry = two_line_registry();
    let pending = registry.pending_question.as_ref().unwrap().id.clone();
    let mut raw = base_batch();
    raw["events"] = json!([{"branch":"B1","kind":"NEW_REASON","proposition":"Lives matter","evidence":"prefer","previous_question_id":null}]);
    raw["progress_class"] = json!("NEW_REASON");
    let bound = |version: &str, semantic: bool| {
        let mut c = context(registry.clone(), version);
        c.registry.strategy = semantic.then(|| strategy::State::new(Policy::default()));
        store::parse_batch(&c, &raw).unwrap().events[0]
            .previous_question_id
            .clone()
    };
    assert_eq!(
        bound(store::LOCAL_PROMPT_VERSION, false),
        Some(pending.clone())
    );
    assert_eq!(bound(strategy::PROMPT_VERSION, true), Some(pending.clone()));
    assert_eq!(
        bound(store::SOCRATIC_V3_LOCAL_PROMPT_VERSION, false),
        Some(pending.clone())
    );
    assert_eq!(
        bound(strategy::SOCRATIC_V3_PROMPT_VERSION, true),
        Some(pending)
    );
    assert_eq!(bound(store::SOCRATIC_V2_LOCAL_PROMPT_VERSION, false), None);
}

/// 改版前建立的對話（v0.2.10、v0.2.11 與它們的策略組 v0.3.1、v0.3.2，以及 v0.3.0）沿用原本的提示。
#[test]
fn existing_conversations_keep_their_original_prompts() {
    let registry = two_line_registry();
    let mut semantic_registry = registry.clone();
    semantic_registry.strategy = Some(strategy::State::new(Policy::default()));
    let acknowledging = context(registry.clone(), store::ACKNOWLEDGING_LOCAL_PROMPT_VERSION);
    let open = context(registry, store::OPEN_QUESTION_LOCAL_PROMPT_VERSION);
    let acknowledging_semantic = context(
        semantic_registry.clone(),
        strategy::ACKNOWLEDGING_PROMPT_VERSION,
    );
    let open_semantic = context(
        semantic_registry.clone(),
        strategy::OPEN_QUESTION_PROMPT_VERSION,
    );
    let legacy_semantic = context(semantic_registry, strategy::LEGACY_PROMPT_VERSION);
    assert_eq!(
        store::ACKNOWLEDGING_LOCAL_PROMPT_VERSION,
        "addc-local-v0.2.10"
    );
    assert_eq!(
        store::OPEN_QUESTION_LOCAL_PROMPT_VERSION,
        "addc-local-v0.2.11"
    );
    assert_eq!(
        strategy::ACKNOWLEDGING_PROMPT_VERSION,
        "addc-local-v0.3.1-phase-a"
    );
    assert_eq!(
        strategy::OPEN_QUESTION_PROMPT_VERSION,
        "addc-local-v0.3.2-phase-a"
    );
    for language in ["zh-TW", "en", "es"] {
        let a = store::local_prompt(&acknowledging, "Synthetic topic", language);
        let o = store::local_prompt(&open, "Synthetic topic", language);
        let a_s = store::local_prompt(&acknowledging_semantic, "Synthetic topic", language);
        let o_s = store::local_prompt(&open_semantic, "Synthetic topic", language);
        let l_s = store::local_prompt(&legacy_semantic, "Synthetic topic", language);
        assert!(
            a.starts_with(store::ACKNOWLEDGING_LOCAL_PROMPT_VERSION),
            "{a}"
        );
        assert!(
            o.starts_with(store::OPEN_QUESTION_LOCAL_PROMPT_VERSION),
            "{o}"
        );
        for prompt in [&a, &a_s, &l_s] {
            assert!(prompt.contains(ACKNOWLEDGE_OPENER), "{language}");
            for rule in OPEN_QUESTION_RULES {
                assert!(!prompt.contains(rule), "{language}: {rule:?} leaked");
            }
        }
        for rule in OPEN_QUESTION_RULES {
            assert!(
                o.contains(rule) && o_s.contains(rule),
                "{language}: {rule:?}"
            );
        }
        assert!(!o.contains(ACKNOWLEDGE_OPENER), "{language}");
        for prompt in [&a, &o, &a_s, &o_s, &l_s] {
            for section in SOCRATIC_SECTIONS.iter().chain(&FIRST_MOVE_RULES) {
                assert!(!prompt.contains(section), "{language}: {section:?} leaked");
            }
        }
        // 舊版的帳本協定層都還在
        for layer in [
            "is not a request to end",
            "Reference transport:",
            "Question binding:",
            "Evidence updates:",
        ] {
            assert!(
                a.contains(layer) && o.contains(layer),
                "{language}: {layer}"
            );
        }
        assert_eq!(
            without_layer(&a_s),
            a,
            "{language}: v0.3.1 still wraps v0.2.10"
        );
        assert_eq!(
            without_layer(&o_s),
            o,
            "{language}: v0.3.2 still wraps v0.2.11"
        );
        for (prompt, version) in [
            (&a_s, strategy::ACKNOWLEDGING_PROMPT_VERSION),
            (&o_s, strategy::OPEN_QUESTION_PROMPT_VERSION),
        ] {
            assert!(
                prompt.contains(&format!("{} {version}", strategy::LAYER_START)),
                "{language}"
            );
        }
    }
    for version in [
        strategy::ACKNOWLEDGING_PROMPT_VERSION,
        strategy::OPEN_QUESTION_PROMPT_VERSION,
    ] {
        assert!(strategy::is_prompt_version(version));
        assert!(!strategy::bounds_history(version));
    }
}

/// 資料庫裡的既有對話在改版後照樣讀得到。
#[sqlx::test]
async fn existing_conversations_still_load(pool: PgPool) {
    let a = seed_actors(&test_app(pool.clone())).await;
    for (strategy_on, version) in [
        (false, store::ACKNOWLEDGING_LOCAL_PROMPT_VERSION),
        (false, store::OPEN_QUESTION_LOCAL_PROMPT_VERSION),
        (false, store::SOCRATIC_V1_LOCAL_PROMPT_VERSION),
        (false, store::SOCRATIC_V2_LOCAL_PROMPT_VERSION),
        (false, store::SOCRATIC_V3_LOCAL_PROMPT_VERSION),
        (true, strategy::ACKNOWLEDGING_PROMPT_VERSION),
        (true, strategy::OPEN_QUESTION_PROMPT_VERSION),
        (true, strategy::SOCRATIC_V1_PROMPT_VERSION),
        (true, strategy::SOCRATIC_V2_PROMPT_VERSION),
        (true, strategy::SOCRATIC_V3_PROMPT_VERSION),
    ] {
        let mut config = ab_config();
        config.exploration_strategy_ab = None;
        if !strategy_on {
            config.exploration_strategy = None;
        }
        let app = test_app_with_config(pool.clone(), FakeAi::with(vec![]), config);
        let id = start_conversation(&app, &a).await;
        seed_student_message(&pool, &id, "Synthetic input").await;
        let uuid: Uuid = id.parse().unwrap();
        sqlx::query("UPDATE exploration_states SET prompt_version=$2 WHERE conversation_id=$1")
            .bind(uuid)
            .bind(version)
            .execute(&pool)
            .await
            .unwrap();
        let loaded = store::context(&pool, uuid)
            .await
            .unwrap_or_else(|e| panic!("{version} should still load: {e}"))
            .unwrap();
        assert_eq!(loaded.prompt_version, version);
    }
}

fn ab_config() -> socrates_chat_backend::config::Config {
    let mut c = test_config();
    c.exploration_dynamic_experiment = true;
    c.exploration_view_enabled = true;
    c.exploration_parameters.validated_evidence_updates = true;
    c.exploration_strategy = Some(Policy::default());
    c.exploration_strategy_ab = Some(50);
    c
}

type StateRow = (String, String, String, Json<Registry>);

async fn state_row(pool: &PgPool, id: &str) -> StateRow {
    sqlx::query_as(
        "SELECT prompt_version, rule_version, parameter_version, state FROM exploration_states WHERE conversation_id=$1",
    )
    .bind(id.parse::<Uuid>().unwrap())
    .fetch_one(pool)
    .await
    .unwrap()
}

fn first_turn(with_strategy: bool) -> Script {
    let mut exploration = base_batch();
    exploration["branch_operations"] = json!([{"op":"ADD","reference":"NEW1","proposition":"Prefer pulling","label":"Choice","evidence":"prefer","supersedes":null}]);
    exploration["events"] = json!([{"branch":"NEW1","kind":"CORE_CLAIM","proposition":"Prefer pulling","evidence":"prefer","previous_question_id":null}]);
    exploration["next_question"] = json!({"text":"Why?","branch":"NEW1","debt":null,"opens_topic":false,"pending_label":"reason"});
    exploration["current_topic_status"] = json!("open");
    exploration["progress_class"] = json!("NEW_CORE_OR_MAJOR_BREAKTHROUGH");
    exploration["strategy"] = if with_strategy {
        json!({"input_class":"NEW_INFORMATION","evidence":"prefer","reason":"A student-supported position needs further exploration","previous_reply_quote":null,"confirmed_event":null,"local_converged":false,"local_reason":"The reason remains open","contradictions":[],"candidates":[{"target_id":"T1","axis_id":"NEW1","objective":"Understand the reason without changing the position","evidence_refs":["event:0"],"missing_information":"The reason for this choice","relevance":0.8,"novelty":0.8,"debt_id":null,"debt_weight":0.,"transition_cost":0.1,"repetition_risk":0.1}],"decision":{"strategy":"DEEPEN","target_id":"T1","reason":"Follow the student's position","excluded":[]}})
    } else {
        Value::Null
    };
    let body =
        json!({"reply":"Why?","question_type":"reason","exploration":exploration}).to_string();
    Script::Reply(vec![Box::leak(body.into_boxed_str())])
}

#[sqlx::test]
async fn ab_conversations_get_a_fixed_recorded_arm_and_the_same_base_prompt(pool: PgPool) {
    let a = seed_actors(&test_app(pool.clone())).await;
    let ai = FakeAi::structured(vec![first_turn(false), first_turn(true)]);
    let app = test_app_with_config(pool.clone(), ai.clone(), ab_config());
    let (mut control, mut semantic) = (None, None);
    // 分組看隨機的對話 ID：開到兩組都有為止（64 場都同組的機率約 1e-19）
    for _ in 0..64 {
        let id = start_conversation(&app, &a).await;
        let (prompt_version, rule_version, parameter_version, Json(state)) =
            state_row(&pool, &id).await;
        let assignment = state
            .strategy_ab
            .clone()
            .expect("A/B conversations record their arm");
        assert_eq!(
            assignment,
            strategy::assign(id.parse().unwrap(), 50),
            "the recorded arm is recomputable from the conversation ID"
        );
        assert_eq!(
            parameter_version,
            ab_config().exploration_parameters.version
        );
        match assignment.arm {
            Arm::Semantic => {
                assert_eq!(prompt_version, strategy::PROMPT_VERSION);
                assert_eq!(rule_version, strategy::RULE_VERSION);
                assert!(state.strategy.is_some());
                semantic.get_or_insert(id);
            }
            Arm::Control => {
                assert_eq!(prompt_version, store::LOCAL_PROMPT_VERSION);
                assert_eq!(rule_version, store::LOCAL_RULE_VERSION);
                assert!(state.strategy.is_none());
                control.get_or_insert(id);
            }
        }
        if control.is_some() && semantic.is_some() {
            break;
        }
    }
    let (control, semantic) = (control.unwrap(), semantic.unwrap());
    for id in [&control, &semantic] {
        let (status, events) = student_says_events(&app, &a, id, "I prefer pulling").await;
        assert_eq!(status, StatusCode::OK);
        events.unwrap();
    }
    let requests = ai.requests.lock().unwrap().clone();
    assert_eq!(requests.len(), 2);
    let (c, s) = (&requests[0], &requests[1]);
    let state = &c.messages.last().unwrap().content;
    assert!(state.contains("is not a request to end"), "{state}");
    assert!(!c.system.contains("PHASE_A_SEMANTIC_STRATEGY"));
    assert!(s.system.contains("PHASE_A_SEMANTIC_STRATEGY"));
    // 每場對話的標籤不同，比對前先換成同一個字串
    let untagged = |text: &str| {
        let Some(start) = text.find("system-note-") else {
            return text.to_owned();
        };
        let tag = &text[start..start + "system-note-".len() + 32];
        text.replace(tag, "TAG")
    };
    assert_eq!(
        untagged(&without_layer(&s.system)),
        untagged(&c.system),
        "the arms differ only by the strategy layer"
    );
    let turns = |r: &socrates_chat_backend::ai::AiRequest| {
        r.messages
            .iter()
            .map(|m| {
                let text = if m.content.contains(strategy::LAYER_START) {
                    without_layer(&m.content)
                } else {
                    m.content.clone()
                };
                format!("{:?}:{}", m.role, untagged(&text))
            })
            .collect::<Vec<_>>()
    };
    assert_eq!(turns(s), turns(c), "both arms see the same history");
    {
        let schemas = ai.schemas.lock().unwrap();
        let has_strategy = |i: usize| {
            schemas[i].schema["properties"]["exploration"]["properties"]
                .as_object()
                .unwrap()
                .contains_key("strategy")
        };
        assert!(!has_strategy(0) && has_strategy(1));
    }
    // 之後的回合不換組：分組與版本照建立時的紀錄
    let (control_version, _, _, Json(control_state)) = state_row(&pool, &control).await;
    let (semantic_version, _, _, Json(semantic_state)) = state_row(&pool, &semantic).await;
    assert_eq!(control_version, store::LOCAL_PROMPT_VERSION);
    assert_eq!(semantic_version, strategy::PROMPT_VERSION);
    assert_eq!(control_state.strategy_ab.unwrap().arm, Arm::Control);
    assert_eq!(semantic_state.strategy_ab.unwrap().arm, Arm::Semantic);
    assert_eq!(control_state.revision, 1);
    assert_eq!(semantic_state.revision, 1);
}

/// 只開 semantic（不是 A/B）的新對話不記分組；既有的 v0.3.0 策略對話照樣讀得到，
/// 對照組的對話不能被當成策略版本讀取。
#[sqlx::test]
async fn non_ab_and_existing_conversations_are_unaffected(pool: PgPool) {
    let a = seed_actors(&test_app(pool.clone())).await;
    let mut config = ab_config();
    config.exploration_strategy_ab = None;
    let app = test_app_with_config(pool.clone(), FakeAi::with(vec![]), config);
    let id = start_conversation(&app, &a).await;
    let (prompt_version, _, _, Json(state)) = state_row(&pool, &id).await;
    assert_eq!(prompt_version, strategy::PROMPT_VERSION);
    assert!(state.strategy.is_some());
    assert!(
        state.strategy_ab.is_none(),
        "plain semantic mode records no arm"
    );
    let uuid: Uuid = id.parse().unwrap();
    seed_student_message(&pool, &id, "Synthetic input").await;
    sqlx::query("UPDATE exploration_states SET prompt_version=$2 WHERE conversation_id=$1")
        .bind(uuid)
        .bind(strategy::LEGACY_PROMPT_VERSION)
        .execute(&pool)
        .await
        .unwrap();
    let legacy = store::context(&pool, uuid)
        .await
        .expect("existing v0.3.0 strategy conversations keep working")
        .unwrap();
    assert_eq!(legacy.prompt_version, strategy::LEGACY_PROMPT_VERSION);

    let mut config = ab_config();
    config.exploration_strategy = None;
    config.exploration_strategy_ab = None;
    let app = test_app_with_config(pool.clone(), FakeAi::with(vec![]), config);
    let id = start_conversation(&app, &a).await;
    seed_student_message(&pool, &id, "Synthetic input").await;
    let uuid: Uuid = id.parse().unwrap();
    for version in [strategy::LEGACY_PROMPT_VERSION, strategy::PROMPT_VERSION] {
        sqlx::query("UPDATE exploration_states SET prompt_version=$2 WHERE conversation_id=$1")
            .bind(uuid)
            .bind(version)
            .execute(&pool)
            .await
            .unwrap();
        assert!(
            store::context(&pool, uuid).await.is_err(),
            "a conversation without strategy state never loads as {version}"
        );
    }
}
