import type { AssistantRuntime, ThreadMessageLike } from '@assistant-ui/react'
import type { ConversationDetail } from '@/lib/types'

type Saved = Pick<ConversationDetail, 'messages'>

export function toThreadMessages(detail: Saved): ThreadMessageLike[] {
  return detail.messages.map((m) => ({
    id: m.id,
    role: m.role === 'student' ? 'user' : 'assistant',
    content: [{ type: 'text', text: m.content }],
    createdAt: new Date(m.created_at),
    ...(m.role === 'ai' ? { status: { type: 'complete', reason: 'stop' } as const } : {}),
  }))
}

/** 已結束的對話以後端保存的為準；畫面已經一致時不重建，避免打斷最後一則回覆的逐字顯示。 */
export function syncSavedThread(runtime: AssistantRuntime, detail: Saved, signal: AbortSignal) {
  const { thread } = runtime
  const sync = () => {
    const shown = thread.getState().messages.flatMap((m) => {
      const text = m.content.map((p) => (p.type === 'text' ? p.text : '')).join('\n').trim()
      return text ? [{ student: m.role === 'user', text }] : []
    })
    const same = shown.length === detail.messages.length && shown.every((m, i) => {
      const saved = detail.messages[i]!
      return m.student === (saved.role === 'student') && m.text === saved.content.trim()
    })
    if (!same) thread.reset(toThreadMessages(detail))
  }
  if (!thread.getState().isRunning) return sync()
  // 回覆還在收尾時先等它結束，才不會被這一輪寫回舊內容
  const stop = thread.subscribe(() => {
    if (thread.getState().isRunning) return
    stop()
    signal.removeEventListener('abort', stop)
    sync()
  })
  signal.addEventListener('abort', stop, { once: true })
}
