import type { AssistantRuntime } from '@assistant-ui/react'
import { useEffect } from 'react'
import { useAuth } from '@/auth/auth-context'
import { readChatDraft, saveChatDraft } from '@/lib/chat-drafts'

/** 還沒送出的回答：打開對話時放回輸入框，之後隨輸入保存；送出或清空輸入框、討論結束時刪除。 */
export function useChatDraft(runtime: AssistantRuntime, conversationId: string, ended: boolean) {
  const auth = useAuth()
  const userId = auth.status === 'authed' ? auth.me.id : undefined
  useEffect(() => {
    if (userId === undefined) return
    if (ended) {
      saveChatDraft(userId, conversationId, '')
      return
    }
    const { composer } = runtime.thread
    let last = composer.getState().text
    const saved = readChatDraft(userId, conversationId)
    if (!last && saved) {
      last = saved
      composer.setText(saved)
    }
    return composer.subscribe(() => {
      const { text } = composer.getState()
      if (text === last) return
      last = text
      saveChatDraft(userId, conversationId, text)
    })
  }, [runtime, conversationId, userId, ended])
}
