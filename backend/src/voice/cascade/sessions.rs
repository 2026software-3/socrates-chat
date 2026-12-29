use std::{
    collections::{HashMap, HashSet},
    sync::{Arc, Mutex},
};

use serde_json::json;
use tokio::sync::{Mutex as TurnLock, mpsc};
use uuid::Uuid;

use crate::{
    mutex::lock,
    voice::nodes::{Node, NodeId},
};

pub(super) const SESSION_PREFIX: &str = "voice-session:";

pub fn voice_session_prompt(token: &str) -> String {
    format!("{SESSION_PREFIX}{token}")
}

struct Live {
    user: Uuid,
    conversation: Uuid,
    /// 這場綁定的節點；內部端點用它確認呼叫者的密鑰屬於同一個節點
    node: NodeId,
    /// cascade 上一次送來、已保存的學生發言與歷史中的學生訊息數
    spoken: String,
    user_turns: usize,
    /// 同一場一次處理一句：比對上一句到保存之間不能插入別的請求
    turn: Arc<TurnLock<()>>,
    notices: mpsc::UnboundedSender<String>,
}

#[derive(Default)]
struct Sessions {
    by_token: HashMap<String, Live>,
    users: HashSet<Uuid>,
    counts: HashMap<NodeId, usize>,
}

impl Sessions {
    /// 在候選裡選場次最少、未滿的節點；選擇與加一必須在同一把鎖內（呼叫端持有鎖）。
    fn pick<'a>(&self, candidates: &'a [Node]) -> Option<&'a Node> {
        let count = |n: &Node| self.counts.get(&n.id).copied().unwrap_or(0);
        candidates
            .iter()
            .filter(|n| n.max_sessions.is_none_or(|max| count(n) < max))
            .min_by(|a, b| a.pick_key(count(a)).cmp(&b.pick_key(count(b))))
    }

    fn release(&mut self, node: NodeId) {
        if let Some(n) = self.counts.get_mut(&node) {
            *n = n.saturating_sub(1);
            if *n == 0 {
                self.counts.remove(&node);
            }
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum OpenError {
    UserBusy,
    /// 沒有可用的節點（全部不健康、暫停或已滿）
    NoNode,
}

/// 進行中的語音對話：一次性代號對應到學生與對話。只在記憶體，多個實例各自計算。
#[derive(Default)]
pub struct VoiceSessions(Mutex<Sessions>);

impl VoiceSessions {
    pub(crate) fn active_count(&self) -> usize {
        lock(&self.0).by_token.len()
    }

    /// 一位學生同時一場；已有進行中的就回 `None`。綁在環境節點、不受場次上限限制。
    pub fn open(self: &Arc<Self>, user: Uuid, conversation: Uuid) -> Option<VoiceSession> {
        let mut sessions = lock(&self.0);
        sessions.users.insert(user).then(|| {
            self.insert(
                &mut sessions,
                user,
                conversation,
                NodeId::Env,
                String::new(),
            )
        })
    }

    /// 直接協調模式開啟場次（一位學生同時一場；受 `VOICE_MAX_SESSIONS` 限制）。
    pub fn open_direct(
        self: &Arc<Self>,
        user: Uuid,
        conversation: Uuid,
        max_sessions: Option<usize>,
    ) -> Result<VoiceSession, OpenError> {
        let mut sessions = lock(&self.0);
        if sessions.users.contains(&user) {
            return Err(OpenError::UserBusy);
        }
        if max_sessions.is_some_and(|max| sessions.by_token.len() >= max) {
            return Err(OpenError::NoNode);
        }
        sessions.users.insert(user);
        Ok(self.insert(
            &mut sessions,
            user,
            conversation,
            NodeId::Env,
            String::new(),
        ))
    }

    /// 依 S-19 的規則選節點並開啟場次：選擇與場次加一在同一把鎖內完成，併發不會超過上限。
    pub fn open_balanced(
        self: &Arc<Self>,
        user: Uuid,
        conversation: Uuid,
        candidates: &[Node],
    ) -> Result<VoiceSession, OpenError> {
        let mut sessions = lock(&self.0);
        if sessions.users.contains(&user) {
            return Err(OpenError::UserBusy);
        }
        let node = sessions.pick(candidates).ok_or(OpenError::NoNode)?;
        let (id, url) = (node.id, node.realtime_url.clone());
        sessions.users.insert(user);
        Ok(self.insert(&mut sessions, user, conversation, id, url))
    }

    fn insert(
        self: &Arc<Self>,
        sessions: &mut Sessions,
        user: Uuid,
        conversation: Uuid,
        node: NodeId,
        url: String,
    ) -> VoiceSession {
        let token = format!("{}{}", Uuid::new_v4().simple(), Uuid::new_v4().simple());
        let (notices, notices_rx) = mpsc::unbounded_channel();
        *sessions.counts.entry(node).or_insert(0) += 1;
        sessions.by_token.insert(
            token.clone(),
            Live {
                user,
                conversation,
                node,
                spoken: String::new(),
                user_turns: 0,
                turn: Arc::default(),
                notices,
            },
        );
        VoiceSession {
            sessions: self.clone(),
            token,
            user,
            conversation,
            node,
            url,
            notices: Some(notices_rx),
        }
    }

    /// 連不上節點時改綁候選中的另一個（呼叫端已排除失敗者）。沒有可選的就維持原綁定並回 `false`，
    /// 場次數照常在 `VoiceSession` 釋放時扣回，不會洩漏。
    pub fn rebind(&self, session: &mut VoiceSession, candidates: &[Node]) -> bool {
        let mut sessions = lock(&self.0);
        let Some(node) = sessions.pick(candidates) else {
            return false;
        };
        let (id, url) = (node.id, node.realtime_url.clone());
        sessions.release(session.node);
        *sessions.counts.entry(id).or_insert(0) += 1;
        if let Some(live) = sessions.by_token.get_mut(&session.token) {
            live.node = id;
        }
        session.node = id;
        session.url = url;
        true
    }

    pub fn counts(&self) -> HashMap<NodeId, usize> {
        lock(&self.0).counts.clone()
    }

    pub fn node_of(&self, token: &str) -> Option<NodeId> {
        lock(&self.0).by_token.get(token).map(|live| live.node)
    }

    pub fn lookup(&self, token: &str) -> Option<(Uuid, Uuid)> {
        lock(&self.0)
            .by_token
            .get(token)
            .map(|live| (live.user, live.conversation))
    }

    pub(super) fn turn_lock(&self, token: &str) -> Option<Arc<TurnLock<()>>> {
        lock(&self.0)
            .by_token
            .get(token)
            .map(|live| live.turn.clone())
    }

    /// 告訴瀏覽器這一輪沒有成功：瀏覽器要結束語音，讓學生重試。這是後端自己發的，不經過 cascade；
    /// 會話已結束時沒有人要聽。
    /// `code` 是學生端要顯示的原因（例如教室的 AI 不可用），沒有就是一般失敗。
    pub(super) fn turn_failed(&self, token: &str, code: Option<&str>) {
        if let Some(live) = lock(&self.0).by_token.get(token) {
            let notice = match code {
                Some(code) => json!({"type": "socrates.turn.failed", "code": code}),
                None => json!({"type": "socrates.turn.failed"}),
            };
            let _ = live.notices.send(notice.to_string());
        }
    }

    /// 這次發言中還沒存過的部分。回覆一個字都沒被聽到時，cascade 會移除回覆，把前後兩句以空格
    /// 併成一則，學生訊息數也就不會增加；兩個條件都成立才去掉舊的部分，學生重複自己的話不受影響。
    pub fn new_speech(&self, token: &str, content: &str, user_turns: usize) -> String {
        let sessions = lock(&self.0);
        let Some(live) = sessions.by_token.get(token) else {
            return content.to_string();
        };
        (user_turns <= live.user_turns && !live.spoken.is_empty())
            .then(|| content.strip_prefix(live.spoken.as_str()))
            .flatten()
            .and_then(|rest| rest.strip_prefix(' '))
            .filter(|rest| !rest.is_empty())
            .unwrap_or(content)
            .to_string()
    }

    /// 學生訊息保存成功後才記下：沒存到的話不能在下次比對時被當成存過而去掉。
    pub(super) fn remember(&self, token: &str, content: &str, user_turns: usize) {
        if let Some(live) = lock(&self.0).by_token.get_mut(token) {
            live.spoken = content.to_string();
            live.user_turns = user_turns;
        }
    }
}

/// 連線結束時釋放，代號也跟著失效。
pub struct VoiceSession {
    sessions: Arc<VoiceSessions>,
    token: String,
    user: Uuid,
    conversation: Uuid,
    node: NodeId,
    pub(super) url: String,
    notices: Option<mpsc::UnboundedReceiver<String>>,
}

impl VoiceSession {
    pub fn token(&self) -> &str {
        &self.token
    }

    pub fn user_id(&self) -> Uuid {
        self.user
    }

    pub fn conversation_id(&self) -> Uuid {
        self.conversation
    }

    pub fn node(&self) -> NodeId {
        self.node
    }

    pub fn take_notices(&mut self) -> Option<mpsc::UnboundedReceiver<String>> {
        self.notices.take()
    }
}

impl Drop for VoiceSession {
    fn drop(&mut self) {
        let mut sessions = lock(&self.sessions.0);
        sessions.by_token.remove(&self.token);
        sessions.users.remove(&self.user);
        sessions.release(self.node);
    }
}
