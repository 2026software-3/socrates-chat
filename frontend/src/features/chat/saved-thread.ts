import type { AssistantRuntime, ThreadMessageLike } from '@assistant-ui/react'
import type { ConversationDetail } from '@/lib/types'
import { decodeHtmlEntities } from '@/lib/html-decode'

type Saved = Pick<ConversationDetail, 'messages'>

export function toThreadMessages(detail: Saved): ThreadMessageLike[] {
  return detail.messages.map((m) => ({
    id: m.id,
    role: m.role === 'student' ? 'user' : 'assistant',
    content: [{ type: 'text', text: decodeHtmlEntities(m.content) }],
    createdAt: new Date(m.created_at),
    ...(m.role === 'ai' ? { status: { type: 'complete', reason: 'stop' } as const } : {}),
  }))
}

/** 已結束的對話以後端保存的為準；畫面已經一致時不重建，避免打斷最後一則回覆的逐字顯示。 */
export function syncSavedThread(runtime: AssistantRuntime, detail: Saved, signal: AbortSignal) {
  const { thread } = runtime
  const sync = () => {
    const shown = thread.getState().messages.flatMap((m) => {
      const text = decodeHtmlEntities(m.content.map((p) => (p.type === 'text' ? p.text : '')).join('\n')).trim()
      return text ? [{ student: m.role === 'user', text }] : []
    })
    const same = shown.length === detail.messages.length && shown.every((m, i) => {
      const saved = detail.messages[i]!
      return m.student === (saved.role === 'student') && m.text === decodeHtmlEntities(saved.content).trim()
    })
    if (!same) thread.reset(toThreadMessages(detail))
  }
  whenIdle(runtime, signal, sync)
}


/** 移除被拒絕的訊息（與它之後的空回覆）。留下的訊息改用後端 ID；onDropped 收到最後一則的 ID。 */
export function dropUnsent(
  runtime: AssistantRuntime,
  unsentId: string,
  serverIdOf: (localId: string) => string | undefined,
  signal: AbortSignal,
  onDropped: (lastId: string | undefined) => void,
) {
  whenIdle(runtime, signal, () => {
    const { messages } = runtime.thread.getState()
    const index = messages.findIndex((m) => m.id === unsentId)
    if (index < 0) return
    const kept = messages.slice(0, index).map((m) => ({ ...m, id: serverIdOf(m.id) ?? m.id }))
    onDropped(kept.at(-1)?.id)
    runtime.thread.reset(kept)
  })
}

/** 回覆還在收尾時先等它結束，才不會被這一輪寫回舊內容。 */
function whenIdle({ thread }: AssistantRuntime, signal: AbortSignal, run: () => void) {
  if (!thread.getState().isRunning) return run()
  const stop = thread.subscribe(() => {
    if (thread.getState().isRunning) return
    stop()
    signal.removeEventListener('abort', stop)
    run()
  })
  signal.addEventListener('abort', stop, { once: true })
}
