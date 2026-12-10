//! Synthetic pure-validator/scoring benchmark; excludes DB, provider and network.
//! No timing assertions or automatic configuration changes.
use serde_json::json;
use socrates_chat_backend::{
    argument_registry::{Branch, LedgerEvent, PendingQuestion, Registry, TurnEvidence},
    dialogue_scoring::Parameters,
    exploration_events::{Batch, EventType},
};
use std::time::Instant;
use uuid::Uuid;

fn prefix(axes: usize, events: usize) -> Registry {
    let mut r = Registry::new(Parameters::default()).unwrap();
    for n in 0..axes {
        r.branches.push(Branch {
            id: Uuid::from_u128(n as u128 + 1).to_string(),
            proposition: format!("Synthetic claim {n}"),
            label: format!("Topic {n}"),
            status: "active".into(),
            created_order: n,
            evidence_refs: vec![],
            score: 0.,
            debt: 0.,
            revised_at: 0.,
            superseded_by: None,
        });
    }
    for n in 0..events {
        r.events.push(LedgerEvent {
            id: Uuid::from_u128(n as u128 + 100_000).to_string(),
            student_message_id: Uuid::from_u128(n as u128 + 200_000),
            branch: r.branches[n % axes].id.clone(),
            kind: if n < axes {
                EventType::CoreClaim
            } else {
                EventType::NewReason
            },
            proposition: format!("Historical fact {n}"),
            evidence: "Synthetic historical evidence".into(),
            question_id: None,
            active: true,
        });
    }
    r.pending_question = Some(PendingQuestion {
        id: Uuid::from_u128(999_999).to_string(),
        text: "Why?".into(),
        branch: Some(r.branches[0].id.clone()),
        opens_topic: false,
        debt: None,
        pending_label: None,
    });
    r.recompute().unwrap();
    r
}

fn run() -> Result<(), String> {
    let samples = match std::env::args().nth(1) {
        Some(n) => n
            .parse::<usize>()
            .map_err(|_| "samples must be an integer")?,
        None => 100,
    };
    if !(10..=10_000).contains(&samples) {
        return Err("samples must be 10..10000".into());
    }
    let mut results = vec![];
    for (axes, events) in [(3, 30), (16, 1_000), (64, 10_000)] {
        let base = prefix(axes, events);
        for with_event in [false, true] {
            let raw = json!({"schema_version":"addc-events-v0.2","relation":"related","branch_operations":[],
                "events":if with_event {json!([{"branch":base.branches[0].id,"kind":"NEW_REASON","proposition":"A new synthetic reason","evidence":"A new synthetic reason","previous_question_id":null}])}else{json!([])},
                "debt_operations":[],"progress_class":if with_event{"NEW_REASON"}else{"NO_PROGRESS"},"engagement":"answer",
                "next_question":{"text":"Why?","branch":base.branches[0].id,"debt":null,"opens_topic":false,"pending_label":null},
                "current_topic_status":"open","wrapup_intent":"none","major_change":false,"context_incomplete":false});
            let mut times = Vec::with_capacity(samples);
            for n in 0..samples + 10 {
                // Fixture preparation is excluded; the engine's own transactional clone is included.
                let mut state = base.clone();
                let started = Instant::now();
                let parsed = Batch::parse(&raw).map_err(str::to_owned)?;
                state
                    .apply(
                        &parsed,
                        TurnEvidence {
                            student_id: Uuid::from_u128(1_000_000_000 + n as u128),
                            student_text: "A new synthetic reason",
                            reply_text: "Why?",
                            previous_question_heard: true,
                        },
                    )
                    .map_err(str::to_owned)?;
                if n >= 10 {
                    times.push(started.elapsed().as_secs_f64() * 1_000.);
                }
            }
            times.sort_by(f64::total_cmp);
            let quantile = |q: f64| times[((samples as f64 * q).ceil() as usize).saturating_sub(1)];
            results.push(json!({"axes":axes,"ledger_events":events,"operation":if with_event{"new_reason"}else{"no_progress"},
                "samples":samples,"p50_ms":quantile(0.5),"p95_ms":quantile(0.95),"p95_target_ms":10.0,"meets_target_in_this_run":quantile(0.95)<10.}));
        }
    }
    println!(
        "{}",
        json!({"benchmark_version":"addc-pure-v0.2.1","synthetic_only":true,"os":std::env::consts::OS,"arch":std::env::consts::ARCH,
        "debug_assertions":cfg!(debug_assertions),"scope":"JSON value validation and registry apply; excludes fixture preparation, DB, serialization, provider and network",
        "quantile_method":"nearest_rank","results":results})
    );
    Ok(())
}
fn main() {
    if let Err(error) = run() {
        eprintln!("{error}");
        std::process::exit(1);
    }
}
