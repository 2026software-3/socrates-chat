//! Offline replay of validated ADDC batches. No provider calls, keys or automatic deployment.
use serde::Deserialize;
use serde_json::json;
use socrates_chat_backend::{
    argument_registry::{PendingQuestion, Registry, TurnEvidence},
    dialogue_scoring::Parameters,
    exploration_store::{self, Context},
};
use std::{
    collections::BTreeMap,
    io::{self, BufRead},
};
use uuid::Uuid;

#[derive(Deserialize)]
struct Row {
    strategy_policy: Option<socrates_chat_backend::exploration_strategy::Policy>,
    #[serde(default)]
    local_active: bool,
    prompt_version: Option<String>,
    conversation_id: String,
    group_id: String,
    topic_group: String,
    language: String,
    student_message_id: Uuid,
    turn_index: u64,
    student_text: String,
    reply_text: String,
    previous_question_heard: bool,
    previous_question_binding: Option<PendingQuestion>,
    previous_state_revision: Option<u64>,
    batch: serde_json::Value,
    human_action: Option<String>,
    ready_interval: Option<[u64; 2]>,
    stop_interval: Option<[u64; 2]>,
}

fn run() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<_> = std::env::args().skip(1).collect();
    let parameters = match args.as_slice() {
        [] => Parameters::default(),
        [flag, path] if flag == "--parameters" => {
            serde_json::from_str(&std::fs::read_to_string(path)?)?
        }
        _ => {
            return Err(
                "usage: replay_addc [--parameters config.json] < deidentified.jsonl".into(),
            );
        }
    };
    parameters.validate().map_err(|_| "invalid parameters")?;
    let mut states: BTreeMap<String, (Registry, u64, String)> = BTreeMap::new();
    for (line_no, line) in io::stdin().lock().lines().enumerate() {
        let line = line?;
        if line.trim().is_empty() {
            continue;
        }
        let row: Row =
            serde_json::from_str(&line).map_err(|_| format!("invalid row {}", line_no + 1))?;
        let entry = states.entry(row.conversation_id.clone()).or_insert((
            Registry::new(parameters.clone()).map_err(|_| "invalid parameters")?,
            0,
            row.group_id.clone(),
        ));
        if row.turn_index <= entry.1 || entry.2 != row.group_id {
            return Err(format!("invalid order/group at row {}", line_no + 1).into());
        }
        if entry.1 == 0 {
            if row
                .strategy_policy
                .as_ref()
                .is_some_and(|p| !row.local_active || !p.valid())
            {
                return Err("invalid replay strategy policy".into());
            }
            entry.0.strategy = row
                .strategy_policy
                .map(socrates_chat_backend::exploration_strategy::State::new);
        }
        if entry.1 != 0 && entry.0.local_autonomy != row.local_active {
            return Err(format!("mixed replay modes at row {}", line_no + 1).into());
        }
        entry.0.local_autonomy = row.local_active;
        entry.1 = row.turn_index;
        if let Some(revision) = row.previous_state_revision {
            if revision < entry.0.revision || revision >= i64::MAX as u64 {
                return Err(format!("invalid revision at row {}", line_no + 1).into());
            }
            entry.0.revision = revision;
        }
        if let Some(question) = row.previous_question_binding {
            if question.branch.is_none() && question.opens_topic {
                entry.0.active_topic_id = None;
                entry.0.local_explorations = 0;
                entry.0.local_no_progress = 0;
            }
            entry.0.pending_question = Some(question);
        }
        let parsed = if socrates_chat_backend::exploration_store::context_complete(&entry.0) {
            if row.batch.is_null() {
                Err("missing_metadata")
            } else {
                exploration_store::parse_batch(
                    &Context {
                        registry: entry.0.clone(),
                        prompt_version: row.prompt_version.unwrap_or_else(|| {
                            socrates_chat_backend::exploration_events::PROMPT_VERSION.into()
                        }),
                        student_id: row.student_message_id,
                        student_text: row.student_text.clone(),
                        prompts:
                            socrates_chat_backend::exploration_socratic::prompts::Prompts::built_in(
                            ),
                        previous_question_heard: row.previous_question_heard,
                    },
                    &row.batch,
                )
            }
        } else {
            Err("context_budget_incomplete")
        };
        let result = parsed.as_ref().map_err(|e| *e).and_then(|batch| {
            entry.0.apply(
                batch,
                TurnEvidence {
                    student_id: row.student_message_id,
                    student_text: &row.student_text,
                    reply_text: &row.reply_text,
                    previous_question_heard: row.previous_question_heard,
                },
            )
        });
        let (accepted, progress, progress_observed, reason) = match result {
            Ok(e) => (
                true,
                e.progress_observed.then_some(e.progress),
                e.progress_observed,
                e.reason,
            ),
            Err(reason) => {
                entry.0.revision += 1;
                entry.0.rejected_turns += 1;
                entry.0.partial = true;
                exploration_store::bind_rejected_question(
                    &mut entry.0,
                    parsed.as_ref().ok(),
                    row.student_message_id,
                    &row.reply_text,
                    row.previous_question_heard,
                    reason,
                );
                (false, None, false, reason.to_owned())
            }
        };
        println!(
            "{}",
            json!({"conversation_id":row.conversation_id,"group_id":row.group_id,"topic_group":row.topic_group,"language":row.language,
            "turn_index":row.turn_index,"accepted":accepted,"scores":entry.0.scores,"progress":progress,"progress_observed":progress_observed,"candidate":entry.0.candidate,"reason":reason,
            "human_action":row.human_action,"ready_interval":row.ready_interval,"stop_interval":row.stop_interval,
            "rule_version":if row.local_active {exploration_store::local_rule_version(&entry.0)} else {"addc-v0.2"},"parameter_version":parameters.version,
            "mode":if row.local_active {"local_active"} else {"shadow"},"mathematics":socrates_chat_backend::exploration_debug::mathematics(&entry.0)})
        );
    }
    Ok(())
}

fn main() {
    if let Err(error) = run() {
        eprintln!("{error}");
        std::process::exit(1);
    }
}
