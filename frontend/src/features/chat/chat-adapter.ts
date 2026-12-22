import type { ChatModelAdapter, ChatModelRunResult } from '@assistant-ui/react'
import { type ReplyEvent, type SendEvent, sendMessage, streamReply } from '@/features/chat/sse'
import { api, isAbortError, isApiError } from '@/lib/api'
import type { ConversationDetail, MessageSource, SentMessage, StreamDone } from '@/lib/types'

export type ChatAdapterOptions = {
  conversationId: string
  persistedIds?: Iterable<string>
  /** 載入時已保存的訊息（學生與 AI）：對話串用的就是後端 ID。 */
  savedIds?: Iterable<string>
  takeSource?: () => MessageSource
  /** 送出時才讀，對話中切換介面語言後下一則就用新語言。 */
  takeLanguage?: () => string
  takeVoiceTurn?: () => AsyncIterable<string> | undefined
  onSent?: (sent: SentMessage) => void
  onDone?: (done: StreamDone) => void
  /** 對話已在別處結束；unsent 表示這則訊息被拒絕、沒有保存。 */
  onEnded?: (result: { unsent: boolean }) => void
  /** 編輯送出（S-02.5）已開好的串流：第一個事件（改寫好的訊息）已讀走，接著只剩新回覆。 */
  takeEdit?: () => PendingEdit | undefined
}

export type PendingEdit = { sent: SentMessage; events: AsyncGenerator<SendEvent>; abort: () => void }

export type ChatAdapter = ChatModelAdapter & {
  /** 對話串裡的訊息對應的後端訊息 ID；還沒存到後端（或不知道）時為 undefined。 */
  serverIdOf: (localId: string) => string | undefined
  /** 因對話已結束而被後端拒絕、沒有保存的訊息。 */
  refusedId: () => string | undefined
  /** 語音對話結束後，用重新載入的詳情補上對話串訊息的後端 ID。 */
  adoptServerIds: (pairs: Iterable<readonly [localId: string, serverId: string]>) => void
}


export function createChatAdapter(options: ChatAdapterOptions): ChatAdapter {
  const persisted = new Set<string>(options.persistedIds ?? [])
  const unconfirmed = new Map<string, string>()
  let refusedId: string | undefined
  const serverIds = new Map<string, string>([...(options.savedIds ?? [])].map((id) => [id, id]))
  const notifyDone = (done: StreamDone, assistantId: string | undefined) => {
    if (assistantId && done.message_id) serverIds.set(assistantId, done.message_id)
    try {
      options.onDone?.(done)
    } catch {
    }
  }
  return {
    serverIdOf: (localId) => serverIds.get(localId),
    refusedId: () => refusedId,
    adoptServerIds(pairs) {
      for (const [localId, serverId] of pairs) serverIds.set(localId, serverId)
    },
    async *run({ messages, abortSignal, unstable_assistantMessageId: assistantId }): AsyncGenerator<ChatModelRunResult, void> {
      const last = messages.at(-1)
      if (!last || last.role !== 'user') return
      const edit = options.takeEdit?.()
      if (edit) {
        persisted.add(last.id)
        serverIds.set(last.id, edit.sent.id)
        options.onSent?.(edit.sent)
        if (abortSignal.aborted) edit.abort()
        else abortSignal.addEventListener('abort', edit.abort, { once: true })
      }
      const voiceTurn = edit ? undefined : options.takeVoiceTurn?.()
      if (voiceTurn) {
        persisted.add(last.id)
        let text = ''
        try {
          for await (const delta of voiceTurn) {
            if (abortSignal.aborted) return
            text += delta
            yield { content: [{ type: 'text', text }] }
          }
        } catch {
          persisted.delete(last.id)
          unconfirmed.set(last.id, lastText(last))
          yield { status: { type: 'incomplete', reason: 'error', error: 'ai_unavailable' } }
        }
        return
      }
      let onlyStream = persisted.has(last.id)
      try {
        const spoken = unconfirmed.get(last.id)
        if (spoken !== undefined) {
          unconfirmed.delete(last.id)
          if (await serverHasStudentMessage(options.conversationId, spoken, abortSignal)) persisted.add(last.id)
        }
        onlyStream = persisted.has(last.id)
        let text = ''
        const events: AsyncGenerator<ReplyEvent | { type: 'sent'; sent: SentMessage }> = edit
          ? edit.events
          : onlyStream
          ? streamReply(options.conversationId, abortSignal)
          : sendMessage(
              options.conversationId,
              {
                content: lastText(last),
                source: options.takeSource?.() ?? 'text',
                ...(options.takeLanguage ? { language: options.takeLanguage() } : {}),
              },
              abortSignal,
            )
        for await (const ev of events) {
          if (ev.type === 'sent') {
            persisted.add(last.id)
            serverIds.set(last.id, ev.sent.id)
            options.onSent?.(ev.sent)
          } else if (ev.type === 'delta') {
            text += ev.text
            yield { content: [{ type: 'text', text }] }
          } else {
            notifyDone(ev.done, assistantId)
          }
        }
      } catch (e) {
        if (abortSignal.aborted || isAbortError(e)) return
        if (onlyStream && isApiError(e) && e.code === 'nothing_to_reply') {
          const saved = await savedReply(options.conversationId, abortSignal).catch(() => undefined)
          if (saved) {
            notifyDone(saved.done, assistantId)
            yield { content: [{ type: 'text', text: saved.text }] }
            return
          }
        }
        if (isApiError(e) && e.code === 'conversation_ended') {
          const unsent = !persisted.has(last.id)
          if (unsent) refusedId = last.id
          options.onEnded?.({ unsent })
          return
        }
        yield { status: { type: 'incomplete', reason: 'error', error: isApiError(e) ? e.code : 'internal' } }
      }
    },
  }
}

const lastText = (m: { content: readonly { type: string; text?: string }[] }) =>
  m.content.flatMap((p) => (p.type === 'text' && p.text !== undefined ? [p.text] : [])).join('\n')

async function serverHasStudentMessage(conversationId: string, text: string, signal: AbortSignal): Promise<boolean> {
  const d = await api.get<ConversationDetail>(`/api/conversations/${conversationId}`, signal)
  const lastStudent = d.messages.findLast((m) => m.role === 'student')
  return lastStudent !== undefined && lastStudent.content.includes(text.trim())
}

async function savedReply(
  conversationId: string,
  signal: AbortSignal,
): Promise<{ text: string; done: StreamDone } | undefined> {
  const d = await api.get<ConversationDetail>(`/api/conversations/${conversationId}`, signal)
  const last = d.messages.at(-1)
  if (last?.role !== 'ai') return undefined
  return {
    text: last.content,
    done: { message_id: last.id, question_type: last.question_type, stage: d.stage, suggest_end: d.suggest_end },
  }
}
