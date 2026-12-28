//! 每次依輸出格式從原始歷史重建請求。供應商拒絕 schema 時，上一份請求的提醒不會重複附加。
use crate::{
    ai::{
        AiRequest, ChatRole, ChatTurn, PromptContext, build_system_prompt, closing_instruction,
        lang_check::foreign_share, language_instruction,
    },
    chat::{Conversation, Message, dimension_dialogue},
    exploration_store::{self, Context},
    exploration_strategy,
};

pub(super) struct DimensionContext {
    pub dimensions: serde_json::Value,
    pub covered: Vec<String>,
    pub asked: Vec<String>,
}

pub(super) struct Builder<'a> {
    conv: &'a Conversation,
    dimensions: Option<DimensionContext>,
    exploration: Option<&'a Context>,
    history: Vec<ChatTurn>,
    note_tag: String,
    vague_note: Option<String>,
    remind_language: bool,
    wrap_up_turn: u32,
}

impl<'a> Builder<'a> {
    pub(super) fn new(
        conv: &'a Conversation,
        messages: Vec<Message>,
        dimensions: Option<DimensionContext>,
        exploration: Option<&'a Context>,
        wrap_up_turn: u32,
        max_foreign_share: f64,
    ) -> Self {
        let student = messages.last().filter(|m| m.role == "student");
        let previous = messages.iter().rev().find(|m| m.role == "ai");
        let foreign =
            |m: &Message| foreign_share(&conv.language, &m.content).exceeds(max_foreign_share);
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
            conv,
            dimensions,
            exploration,
            history,
            note_tag,
            vague_note,
            remind_language,
            wrap_up_turn,
        }
    }

    pub(super) fn build(&self, structured: bool) -> AiRequest {
        let Some(context) = self.exploration else {
            return self.standard_request(structured);
        };
        let mut req = if context.registry.local_autonomy {
            self.dynamic_request(context, structured)
        } else {
            // 影子模式沿用原本的對話規則，只附加探索提示。
            let mut req = self.standard_request(structured);
            req.system
                .push_str(&exploration_store::prompt(context, &self.conv.language));
            req
        };
        if let Some(strategy) = &context.registry.strategy {
            if exploration_strategy::bounds_history(&context.prompt_version) {
                exploration_strategy::bound_messages(&mut req.messages);
            }
            // 緩衝式 JSON 與串流式 JSON 都不需要分隔標記的提醒。
            if !strategy.policy.structured_output && !structured {
                exploration_strategy::append_protocol_note(&mut req, &self.note_tag);
            }
        }
        req
    }

    fn standard_request(&self, structured: bool) -> AiRequest {
        let conv = self.conv;
        let system = if let Some(context) = &self.dimensions {
            dimension_dialogue::prompt_for(conv, &context.dimensions, &self.note_tag, structured)
        } else {
            build_system_prompt(&PromptContext {
                title: &conv.title,
                guiding_questions: &conv.guiding_questions,
                stage: conv.stage,
                turn: conv.turn_count,
                wrap_up_turn: self.wrap_up_turn,
                language: &conv.language,
            })
        };
        let mut messages = self.history.clone();
        if let Some(last) = messages.last_mut() {
            // 避免前面累積的追問蓋過系統提示，在模型最後讀到的地方再提醒一次。
            if !conv.dimension_rules && conv.turn_count >= self.wrap_up_turn as i32 {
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
        let parts =
            exploration_store::local_prompt_parts(context, &self.conv.title, &self.conv.language);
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
        if structured {
            system = exploration_store::structured_transport(&system);
        }
        let mut req = AiRequest {
            system,
            messages: self.history.clone(),
        };
        if let Some(turn_state) = &parts.turn_state {
            exploration_store::attach_turn_state(&mut req, turn_state, &self.note_tag);
        }
        req
    }
}
