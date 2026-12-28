use std::{
    collections::HashMap,
    convert::Infallible,
    sync::{Arc, Mutex},
};

use axum::response::sse::{Event, KeepAlive, KeepAliveStream, Sse};
use futures_util::{StreamExt, stream::BoxStream};
use serde::Serialize;
use tokio::sync::{Notify, mpsc};
use tokio_stream::wrappers::UnboundedReceiverStream;
use uuid::Uuid;

use crate::mutex::lock;

pub type EventStream = Sse<KeepAliveStream<BoxStream<'static, Result<Event, Infallible>>>>;

pub(crate) type Abandoned = Arc<Notify>;

type EventTx = mpsc::UnboundedSender<Event>;

pub(crate) enum ReplyText {
    Delta(String),
    Failed(Option<&'static str>),
}

/// 鎖的順序一律先這裡再 `Live`。
#[derive(Default)]
pub struct LiveReplies(Mutex<HashMap<Uuid, Arc<Mutex<Live>>>>);

struct Live {
    text: String,
    watchers: Vec<EventTx>,
    tap: Option<mpsc::UnboundedSender<ReplyText>>,
    heard: Option<usize>,
    sealed: bool,
    failure: Option<&'static str>,
}

pub(crate) struct LiveReply {
    id: Uuid,
    live: Arc<Mutex<Live>>,
}

impl LiveReply {
    pub(super) fn delta(&self, text: &str) {
        let mut live = lock(&self.live);
        live.text.push_str(text);
        if let Some(tap) = &live.tap {
            let _ = tap.send(ReplyText::Delta(text.to_string()));
        }
        let ev = delta_event(text);
        live.watchers.retain(|w| w.send(ev.clone()).is_ok());
    }

    pub(super) fn is_voice(&self) -> bool {
        lock(&self.live).tap.is_some()
    }

    pub(super) fn fail_with(&self, code: &'static str) {
        lock(&self.live).failure = Some(code);
    }

    pub(super) fn seal(&self) -> Option<usize> {
        let mut live = lock(&self.live);
        live.sealed = true;
        live.heard.take()
    }
}

impl LiveReplies {
    pub(crate) fn active_count(&self) -> usize {
        lock(&self.0).len()
    }

    /// 這場對話的回覆是否正在產生（可以接上）。
    pub fn is_live(&self, id: Uuid) -> bool {
        lock(&self.0).contains_key(&id)
    }

    pub(super) fn start(
        &self,
        id: Uuid,
        watcher: EventTx,
        tap: Option<mpsc::UnboundedSender<ReplyText>>,
    ) -> LiveReply {
        let live = Arc::new(Mutex::new(Live {
            text: String::new(),
            watchers: vec![watcher],
            tap,
            heard: None,
            sealed: false,
            failure: None,
        }));
        lock(&self.0).insert(id, live.clone());
        LiveReply { id, live }
    }

    pub(super) fn finish(&self, reply: LiveReply, last: Event, failed: bool) {
        let mut replies = lock(&self.0);
        if replies
            .get(&reply.id)
            .is_some_and(|l| Arc::ptr_eq(l, &reply.live))
        {
            replies.remove(&reply.id);
        }
        let mut live = lock(&reply.live);
        if let Some(tap) = live.tap.take()
            && failed
        {
            let _ = tap.send(ReplyText::Failed(live.failure));
        }
        for w in live.watchers.drain(..) {
            let _ = w.send(last.clone());
        }
    }

    pub(crate) fn cut(&self, id: Uuid, chars: usize) -> bool {
        let replies = lock(&self.0);
        let Some(live) = replies.get(&id) else {
            return false;
        };
        let mut live = lock(live);
        if live.sealed {
            return false;
        }
        live.heard = Some(chars);
        true
    }

    pub(super) fn join(&self, id: Uuid) -> Option<mpsc::UnboundedReceiver<Event>> {
        let replies = lock(&self.0);
        let mut live = lock(replies.get(&id)?);
        let (tx, rx) = mpsc::unbounded_channel();
        if !live.text.is_empty() {
            let _ = tx.send(delta_event(&live.text));
        }
        live.watchers.push(tx);
        Some(rx)
    }
}

/// 只送出一個事件就結束的串流（例如達回合上限、沒有 AI 回覆時）。
pub fn single_event(first: Event) -> EventStream {
    Sse::new(futures_util::stream::once(async move { Ok(first) }).boxed())
        .keep_alive(KeepAlive::default())
}

pub(super) fn event_stream(rx: mpsc::UnboundedReceiver<Event>) -> EventStream {
    Sse::new(UnboundedReceiverStream::new(rx).map(Ok).boxed()).keep_alive(KeepAlive::default())
}

pub fn event(name: &str, data: serde_json::Value) -> Event {
    Event::default().event(name).data(data.to_string())
}

fn delta_event(text: &str) -> Event {
    #[derive(Serialize)]
    struct Delta<'a> {
        text: &'a str,
    }
    Event::default()
        .event("delta")
        .json_data(Delta { text })
        .expect("a string always serializes")
}

#[cfg(test)]
mod tests {
    use serde_json::json;
    use tokio::sync::mpsc::error::TryRecvError;

    use super::*;

    #[test]
    fn a_replaced_reply_finishes_only_itself() {
        let replies = LiveReplies::default();
        let id = Uuid::new_v4();
        let (old_tx, mut old_rx) = mpsc::unbounded_channel();
        let (new_tx, mut new_rx) = mpsc::unbounded_channel();
        let old = replies.start(id, old_tx, None);
        let new = replies.start(id, new_tx, None);

        replies.finish(old, event("error", json!({"code": "ai_unavailable"})), true);
        assert!(old_rx.try_recv().is_ok());
        assert_eq!(old_rx.try_recv().unwrap_err(), TryRecvError::Disconnected);
        assert!(replies.is_live(id));
        assert_eq!(new_rx.try_recv().unwrap_err(), TryRecvError::Empty);

        new.delta("嗨");
        assert!(new_rx.try_recv().is_ok());
        let mut joined = replies.join(id).expect("the new reply is still joinable");
        assert!(joined.try_recv().is_ok());
        replies.finish(new, event("done", json!({})), false);
        assert!(!replies.is_live(id));
        assert!(new_rx.try_recv().is_ok());
        assert!(joined.try_recv().is_ok());
    }
}
