//! 每次依輸出格式從原始歷史重建請求。供應商拒絕 schema 時，上一份請求的提醒不會重複附加。
use crate::{
    AppState,
    ai::{
        AiRequest, ChatRole, ChatTurn, PromptContext, build_system_prompt, closing_instruction,
        lang_check::foreign_share, language_instruction,
    },
    chat::{Conversation, Message, dimension_dialogue, opening},
    exploration_socratic,
    exploration_store::{
        self, Context,
        repair::{self, control, guidance},
    },
};

pub(super) struct DimensionContext {
    pub dimensions: serde_json::Value,
    pub covered: Vec<String>,
    pub asked: Vec<String>,
}

pub(super) struct Builder<'a> {
    state: &'a AppState,
    conv: &'a Conversation,
    dimensions: Option<DimensionContext>,
    exploration: Option<&'a Context>,
    repair_mode: &'a repair::Mode,
    history: Vec<ChatTurn>,
    /// 先前的回覆裡已經有總結或收尾
    summed_up: bool,
    note_tag: String,
    vague_note: Option<String>,
    remind_language: bool,
}

impl<'a> Builder<'a> {
    pub(super) fn new(
        state: &'a AppState,
        conv: &'a Conversation,
        messages: Vec<Message>,
        dimensions: Option<DimensionContext>,
        exploration: Option<&'a Context>,
        repair_mode: &'a repair::Mode,
    ) -> Self {
        let student = messages.last().filter(|m| m.role == "student");
        let previous = messages.iter().rev().find(|m| m.role == "ai");
        // 上一則 AI 回覆或學生這一則是另一種語言時，模型容易跟著切換語言。
        let foreign = |m: &Message| {
            foreign_share(&conv.language, &m.content)
                .exceeds(state.config.language_guard.max_foreign_share)
        };
        let remind_language = student.is_some_and(foreign) || previous.is_some_and(foreign);
        let vague_note = dimensions.as_ref().and_then(|_| {
            let student = student?;
            // 第 1 回合沒有上一則 AI 訊息，含糊或附和的回答仍要附提醒。
            dimension_dialogue::vague_reply_note(
                &conv.language,
                &student.content,
                previous.map_or("", |m| m.content.as_str()),
            )
        });
        let summed_up = exploration_socratic::closed_before(
            messages
                .iter()
                .filter(|m| m.role == "ai" && !crate::care::is_care(&m.content))
                .map(|m| (m.content.as_str(), m.question_type.as_deref())),
            control::button_label(&conv.language),
        );
        let history: Vec<ChatTurn> = messages
            .into_iter()
            .map(|m| ChatTurn {
                role: ChatRole::from_db_role(&m.role),
                content: m.content,
            })
            .collect();
        // 同一場對話的標籤固定，供應商才能快取系統提示與歷史。
        let note_tag = dimension_dialogue::note_tag(conv.id, &history);
        Self {
            state,
            conv,
            dimensions,
            exploration,
            repair_mode,
            history,
            summed_up,
            note_tag,
            vague_note,
            remind_language,
        }
    }

    pub(super) fn history(&self) -> &[ChatTurn] {
        &self.history
    }

    /// 這回合由伺服器請模型收尾。只有動態探索會這樣收尾。
    pub(super) fn closes_now(&self) -> bool {
        self.exploration
            .filter(|context| context.registry.local_autonomy)
            .is_some_and(|context| self.closes_with(self.hints(context)))
    }

    /// 帳本還沒更新完（Delayed）時不收尾。
    fn closes_with(&self, hints: guidance::Hints) -> bool {
        hints == guidance::Hints::Close && matches!(self.repair_mode, repair::Mode::Current)
    }

    fn hints(&self, context: &Context) -> guidance::Hints {
        guidance::hints(
            &self.state.config.exploration_parameters,
            &context.registry,
            self.summed_up,
        )
    }

    pub(super) fn build(&self, structured: bool) -> AiRequest {
        match self.exploration {
            None => self.standard_request(structured),
            Some(context) if context.registry.local_autonomy => {
                self.dynamic_request(context, structured)
            }
            Some(context) => {
                // 影子模式沿用原本的對話規則，只附加探索提示。
                let mut req = self.standard_request(structured);
                req.system
                    .push_str(&exploration_store::prompt(context, &self.conv.language));
                req
            }
        }
    }

    fn standard_request(&self, structured: bool) -> AiRequest {
        let conv = self.conv;
        let wrap_up_turn = self.state.config.wrap_up_turn;
        let system = if let Some(context) = &self.dimensions {
            dimension_dialogue::prompt_for(conv, &context.dimensions, &self.note_tag, structured)
        } else {
            build_system_prompt(&PromptContext {
                title: &conv.title,
                guiding_questions: &conv.guiding_questions,
                stage: conv.stage,
                turn: conv.turn_count,
                wrap_up_turn,
                language: &conv.language,
            })
        };
        let mut messages = self.history.clone();
        if let Some(last) = messages.last_mut() {
            // 避免前面累積的追問蓋過系統提示，在模型最後讀到的地方再提醒一次。
            if !conv.dimension_rules && conv.turn_count >= wrap_up_turn as i32 {
                last.content.push_str("\n\n");
                last.content.push_str(closing_instruction(&conv.language));
            }
            if let Some(context) = &self.dimensions {
                let note = [
                    Some(dimension_dialogue::turn_state(
                        conv,
                        &context.covered,
                        &context.asked,
                    )),
                    dimension_dialogue::turn_note_for(
                        &conv.language,
                        &context.dimensions,
                        &context.covered,
                        conv.converge_ready,
                        structured,
                    ),
                    self.vague_note.clone(),
                ]
                .into_iter()
                .flatten()
                .collect::<Vec<_>>()
                .join("\n");
                last.content.push_str("\n\n");
                last.content
                    .push_str(&dimension_dialogue::wrap_note(&self.note_tag, &note));
            }
            if self.remind_language {
                last.content.push_str("\n\n");
                last.content.push_str(language_instruction(&conv.language));
            }
        }
        AiRequest { system, messages }
    }

    fn dynamic_request(&self, context: &Context, structured: bool) -> AiRequest {
        let conv = self.conv;
        let mut parts = exploration_store::local_prompt_parts(context, &conv.title, &conv.language);
        let hints = self.hints(context);
        self.repair_mode
            .adjust(&mut parts, context, &conv.title, &conv.language, hints);
        let mut system = parts.system;
        if let Some(guard) = exploration_store::loop_guard(context) {
            system.push_str(&guard);
        }
        if let Some(aspect) = exploration_store::aspect_guard(context) {
            system.push_str(&aspect);
        }
        if let Some(closing) = exploration_store::closing_guard(context) {
            system.push_str(&closing);
        }
        // v2 以前的提示建立的對話照原文字
        if exploration_store::has_turn_state(context)
            && let Some(note) = opening::note(conv.id, &conv.guiding_questions)
        {
            system.push_str(&note);
        }
        if structured {
            system = exploration_store::structured_transport(&system);
        }
        let mut req = AiRequest {
            system,
            messages: self.history.clone(),
        };
        if let Some(turn_state) = &parts.turn_state {
            let turn_state = self.with_reminders(context, hints, turn_state);
            exploration_store::attach_turn_state(&mut req, &turn_state, &self.note_tag);
        }
        req
    }

    /// 這回合的狀態後面再接已問過的問題、第一次回答的提醒與題目，離模型寫回覆的地方最近。
    fn with_reminders(
        &self,
        context: &Context,
        hints: guidance::Hints,
        turn_state: &str,
    ) -> String {
        let conv = self.conv;
        // AI 還沒回覆過：學生這一則是在回答開場白
        let first_answer = !conv.guiding_questions.is_empty()
            && !self.history.iter().any(|m| m.role == ChatRole::Assistant);
        let managed = !matches!(self.repair_mode, repair::Mode::Original);
        let closing = self.closes_with(hints);
        let asked = (managed && !closing)
            .then(|| exploration_socratic::asked_before(answered(&self.history)))
            .flatten();
        let turn_state = if let Some(asked) = asked {
            format!("{turn_state}\n\n{asked}")
        } else if first_answer {
            let reminder = exploration_socratic::first_answer_reminder(&context.prompts);
            format!("{turn_state}\n\n{reminder}")
        } else {
            turn_state.to_owned()
        };
        if !managed {
            return turn_state;
        }
        // 收尾的回覆不再開新的話題
        let concept = (self.state.config.exploration_concepts && !closing)
            .then(|| crate::concepts::named_in(&context.student_text))
            .flatten();
        let turn_state = match concept {
            Some(concept) => format!(
                "{turn_state}\n\n{}",
                exploration_socratic::concept_note(&context.prompts, concept)
            ),
            None => turn_state,
        };
        let opening = opening::pick(conv.id, &conv.guiding_questions);
        let topic = exploration_socratic::topic_reminder(&conv.title, opening, closing);
        let check = (!closing)
            .then(|| {
                exploration_socratic::last_check(answered(&self.history), &context.student_text)
            })
            .flatten();
        match check {
            Some(check) => format!("{turn_state}\n\n{topic}\n\n{check}"),
            None => format!("{turn_state}\n\n{topic}"),
        }
    }
}

/// 討論用的每則 AI 回覆，和學生緊接著的回答。
fn answered(history: &[ChatTurn]) -> impl Iterator<Item = (&str, &str)> {
    history
        .windows(2)
        .filter(|pair| pair[0].role == ChatRole::Assistant && pair[1].role != ChatRole::Assistant)
        .map(|pair| (pair[0].content.as_str(), pair[1].content.as_str()))
        .filter(|(reply, _)| !crate::care::is_care(reply))
}
