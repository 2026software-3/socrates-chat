import type { ChatModelAdapter, ChatModelRunResult } from '@assistant-ui/react'
import { type ReplyEvent, sendMessage, streamReply } from '@/features/chat/sse'
import { api, isAbortError, isApiError } from '@/lib/api'
import type { ConversationDetail, MessageSource, SentMessage, StreamDone } from '@/lib/types'

export type ChatAdapterOptions = {
  conversationId: string
  persistedIds?: Iterable<string>
  takeSource?: () => MessageSource
  /** 送出時才讀，對話中切換介面語言後下一則就用新語言。 */
  takeLanguage?: () => string
  takeVoiceTurn?: () => AsyncIterable<string> | undefined
  onSent?: (sent: SentMessage) => void
  onDone?: (done: StreamDone) => void
  onEnded?: () => void
}


export function createChatAdapter(options: ChatAdapterOptions): ChatModelAdapter {
  const savedOnServer = new Set<string>(options.persistedIds ?? [])
  const unconfirmedVoiceText = new Map<string, string>()
  const confirmIfSpoken = async (messageId: string, signal: AbortSignal) => {
    const spoken = unconfirmedVoiceText.get(messageId)
    if (spoken === undefined) return
    unconfirmedVoiceText.delete(messageId)
    if (await serverHasStudentMessage(options.conversationId, spoken, signal)) savedOnServer.add(messageId)
  }
  const notifyDone = (done: StreamDone) => {
    try {
      options.onDone?.(done)
    } catch {
    }
  }
  return {
    async *run({ messages, abortSignal }): AsyncGenerator<ChatModelRunResult, void> {
      const last = messages.at(-1)
      if (!last || last.role !== 'user') return
      const voiceTurn = options.takeVoiceTurn?.()
      if (voiceTurn) {
        savedOnServer.add(last.id)
        let text = ''
        try {
          for await (const delta of voiceTurn) {
            if (abortSignal.aborted) return
            text += delta
            yield { content: [{ type: 'text', text }] }
          }
        } catch {
          savedOnServer.delete(last.id)
          unconfirmedVoiceText.set(last.id, lastText(last))
          yield { status: { type: 'incomplete', reason: 'error', error: 'ai_unavailable' } }
        }
        return
      }
      let alreadySaved = savedOnServer.has(last.id)
      try {
        await confirmIfSpoken(last.id, abortSignal)
        alreadySaved = savedOnServer.has(last.id)
        let text = ''
        const events: AsyncGenerator<ReplyEvent | { type: 'sent'; sent: SentMessage }> = alreadySaved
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
            savedOnServer.add(last.id)
            options.onSent?.(ev.sent)
          } else if (ev.type === 'delta') {
            text += ev.text
            yield { content: [{ type: 'text', text }] }
          } else {
            notifyDone(ev.done)
          }
        }
      } catch (e) {
        if (abortSignal.aborted || isAbortError(e)) return
        if (alreadySaved && isApiError(e) && e.code === 'nothing_to_reply') {
          const saved = await savedReply(options.conversationId, abortSignal).catch(() => undefined)
          if (saved) {
            notifyDone(saved.done)
            yield { content: [{ type: 'text', text: saved.text }] }
            return
          }
        }
        if (isApiError(e) && e.code === 'conversation_ended') {
          options.onEnded?.()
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
    done: { message_id: last.id, question_type: last.question_type, stage: d.stage, suggest_end: d.converge_ready },
  }
}
