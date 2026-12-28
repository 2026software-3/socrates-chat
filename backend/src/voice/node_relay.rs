//! 獨立語音節點（S-21）的本體端中繼。
//!
//! 瀏覽器仍說既有的語音事件（`input_audio_buffer.*`、`response.*`、`socrates.turn.*`），本體把它們
//! 翻成節點的會話協定（`docs/protocol.md`）。對話面的行為全部留在本體：送出訊息、併句、額度、
//! AI 回覆串流、聽到字數的保存、維護模式與字數限制。節點只看音訊與文字，不知道使用者與對話。

mod relay;
mod transport;

pub(crate) use relay::run;
#[allow(unused_imports)]
pub(crate) use transport::{ConnectError, NodeSocket};
