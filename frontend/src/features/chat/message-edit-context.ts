import { type AssistantRuntime } from '@assistant-ui/react'
import { createContext, useMemo, useState } from 'react'
import type { ChatAdapter, PendingEdit } from '@/features/chat/chat-adapter'
import { editMessage } from '@/features/chat/sse'
import { ApiError } from '@/lib/api'

/** 編輯送出時已開好的串流，交給 adapter 在對話串換上修改後的訊息時接著讀。 */
export function createEditHandoff() {
  let pending: PendingEdit | undefined
  return {
    put(edit: PendingEdit) {
      pending = edit
    },
    take() {
      const edit = pending
      pending = undefined
      return edit
    },
  }
}

export type MessageEdit = {
  /** 進行中、教室未封存的對話才能編輯（S-02.5）。 */
  enabled: boolean
  editingId: string | null
  setEditingId: (id: string | null) => void
  serverIdOf: (localId: string) => string | undefined
  /** 所選訊息後面已有存在後端的訊息：送出會刪掉它們，要先確認。 */
  needsConfirm: (localId: string) => boolean
  /** 開啟編輯送出的請求；後端拒絕時回傳錯誤、什麼都不刪，成功則換上修改後的訊息並串流新回覆。 */
  submit: (localId: string, content: string) => Promise<unknown>
}

export const MessageEditContext = createContext<MessageEdit | null>(null)
export const MessageEditProvider = MessageEditContext.Provider

export function useMessageEdit({ conversationId, enabled, adapter, runtime, handoff, takeLanguage, onEdited }: {
  conversationId: string
  enabled: boolean
  adapter: ChatAdapter
  runtime: AssistantRuntime
  handoff: ReturnType<typeof createEditHandoff>
  takeLanguage: () => string
  /** 後端已改寫訊息、刪掉之後的訊息：回合數等依對話內容算出的狀態要重算。 */
  onEdited?: () => void
}): MessageEdit {
  const [editingId, setEditingId] = useState<string | null>(null)
  return useMemo(() => ({
    enabled,
    editingId,
    setEditingId,
    serverIdOf: adapter.serverIdOf,
    needsConfirm(localId) {
      const messages = runtime.thread.getState().messages
      const index = messages.findIndex((m) => m.id === localId)
      return messages.slice(index + 1).some((m) => adapter.serverIdOf(m.id) !== undefined)
    },
    async submit(localId, content) {
      const messages = runtime.thread.getState().messages
      const messageId = adapter.serverIdOf(localId)
      // 畫面上最後一則已保存的訊息；另一個分頁改過對話時後端會回 conversation_changed
      const lastMessageId = messages.map((m) => adapter.serverIdOf(m.id)).findLast((id) => id !== undefined)
      if (messageId === undefined || lastMessageId === undefined) return new ApiError(0, 'message_not_editable', '')
      const controller = new AbortController()
      const events = editMessage(conversationId, messageId,
        { content, last_message_id: lastMessageId, language: takeLanguage() }, controller.signal)
      try {
        const first = await events.next()
        if (first.done || first.value.type !== 'sent') throw new ApiError(0, 'network', '')
        handoff.put({ sent: first.value.sent, events, abort: () => controller.abort() })
      } catch (e) {
        controller.abort()
        return e
      }
      const parentId = runtime.thread.getMessageById(localId).getState().parentId
      setEditingId(null)
      runtime.thread.append({ parentId, sourceId: localId, role: 'user', content: [{ type: 'text', text: content }] })
      onEdited?.()
      return undefined
    },
  }), [enabled, editingId, adapter, runtime, handoff, conversationId, takeLanguage, onEdited])
}
