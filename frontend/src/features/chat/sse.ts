import { ApiError, apiErrorFrom, isAbortError } from '@/lib/api'
import { markAiUsageStale } from '@/lib/ai-usage-events'
import type { SentMessage, StreamDone } from '@/lib/types'

export type SseFrame = { event: string; data: string }

/**
 * 逐段餵入文字的 SSE 解析器（text/event-stream）。
 * 事件框與行結尾（LF、CRLF、CR）可以被任意切在區塊邊界；未知欄位與註解會被忽略。
 */
export class SseParser {
  private line = ''
  private skipLF = false
  private event = ''
  private data: string[] = []

  feed(text: string): SseFrame[] {
    const frames: SseFrame[] = []
    for (const ch of text) {
      if (this.skipLF) {
        this.skipLF = false
        if (ch === '\n') continue
      }
      if (ch === '\r' || ch === '\n') {
        this.skipLF = ch === '\r'
        const frame = this.handleLine(this.line)
        this.line = ''
        if (frame) frames.push(frame)
      } else {
        this.line += ch
      }
    }
    return frames
  }

  end(): SseFrame[] {
    const frames: SseFrame[] = []
    if (this.line !== '') {
      const f = this.handleLine(this.line)
      this.line = ''
      if (f) frames.push(f)
    }
    const last = this.dispatch()
    if (last) frames.push(last)
    return frames
  }

  private dispatch(): SseFrame | null {
    const frame = this.data.length > 0 ? { event: this.event || 'message', data: this.data.join('\n') } : null
    this.event = ''
    this.data = []
    return frame
  }

  private handleLine(line: string): SseFrame | null {
    if (line === '') return this.dispatch()
    if (line.startsWith(':')) return null
    const i = line.indexOf(':')
    const field = i === -1 ? line : line.slice(0, i)
    let value = i === -1 ? '' : line.slice(i + 1)
    if (value.startsWith(' ')) value = value.slice(1)
    if (field === 'event') this.event = value
    else if (field === 'data') this.data.push(value)
    return null
  }
}

/** 讀取 SSE 位元組串流。TextDecoder 用 stream 模式，被切開的多位元組字元不會亂碼。 */
export async function* readSseFrames(body: ReadableStream<Uint8Array>): AsyncGenerator<SseFrame> {
  const reader = body.getReader()
  const decoder = new TextDecoder()
  const parser = new SseParser()
  try {
    for (;;) {
      const { done, value } = await reader.read()
      if (done) break
      yield* parser.feed(decoder.decode(value, { stream: true }))
    }
    yield* parser.feed(decoder.decode())
    yield* parser.end()
  } finally {
    reader.cancel().catch(() => undefined)
  }
}

export type ReplyEvent = { type: 'delta'; text: string } | { type: 'done'; done: StreamDone }
export type SendEvent = { type: 'sent'; sent: SentMessage } | ReplyEvent

function isAbort(e: unknown, signal?: AbortSignal): boolean {
  return signal?.aborted === true || isAbortError(e)
}

function parseJson(data: string): unknown {
  try {
    return JSON.parse(data)
  } catch {
    return undefined
  }
}

function isStreamDone(p: unknown): p is StreamDone {
  if (typeof p !== 'object' || p === null) return false
  const d = p as Record<string, unknown>
  return (d.stage === 1 || d.stage === 2 || d.stage === 3) && typeof d.suggest_end === 'boolean'
}

function isSentMessage(p: unknown): p is SentMessage {
  if (typeof p !== 'object' || p === null) return false
  const m = p as Record<string, unknown>
  return typeof m.id === 'string' && typeof m.auto_ended === 'boolean'
}

async function* openStream(url: string, init: RequestInit, signal?: AbortSignal): AsyncGenerator<SendEvent> {
  try {
    yield* openStreamUnnotified(url, init, signal)
  } finally {
    markAiUsageStale()
  }
}

async function* openStreamUnnotified(url: string, init: RequestInit, signal?: AbortSignal): AsyncGenerator<SendEvent> {
  let res: Response
  try {
    res = await fetch(url, {
      credentials: 'same-origin',
      ...init,
      headers: { Accept: 'text/event-stream', ...init.headers },
      signal,
    })
  } catch (e) {
    if (isAbort(e, signal)) throw e
    throw new ApiError(0, 'network', '')
  }
  if (!res.ok) throw await apiErrorFrom(res)
  if (!res.body) throw new ApiError(0, 'network', '')

  try {
    for await (const frame of readSseFrames(res.body)) {
      const payload = parseJson(frame.data) as Record<string, unknown> | undefined
      if (frame.event === 'message') {
        if (!isSentMessage(payload)) throw new ApiError(0, 'internal', '')
        yield { type: 'sent', sent: payload }
        if (payload.auto_ended) return
      } else if (frame.event === 'delta') {
        if (typeof payload?.text === 'string') yield { type: 'delta', text: payload.text }
      } else if (frame.event === 'done') {
        if (isStreamDone(payload)) yield { type: 'done', done: payload }
        return
      } else if (frame.event === 'error') {
        throw new ApiError(res.status, typeof payload?.code === 'string' ? payload.code : 'internal', '')
      }
    }
  } catch (e) {
    if (e instanceof ApiError || isAbort(e, signal)) throw e
    throw new ApiError(0, 'network', '')
  }
  throw new ApiError(0, 'network', '')
}

export function sendMessage(
  conversationId: string,
  body: { content: string; source: string; language?: string },
  signal?: AbortSignal,
): AsyncGenerator<SendEvent> {
  return openStream(
    `/api/conversations/${conversationId}/messages`,
    { method: 'POST', headers: { 'Content-Type': 'application/json' }, body: JSON.stringify(body) },
    signal,
  )
}

export async function* streamReply(conversationId: string, signal?: AbortSignal): AsyncGenerator<ReplyEvent> {
  for await (const ev of openStream(`/api/conversations/${conversationId}/stream`, {}, signal)) {
    if (ev.type !== 'sent') yield ev
  }
}

/** 編輯先前的學生訊息（回退＝編輯，S-02.5）：事件與一般送出相同，先回改寫好的訊息再串流新回覆。 */
export function editMessage(
  conversationId: string,
  messageId: string,
  body: { content: string; last_message_id: string; language?: string },
  signal?: AbortSignal,
): AsyncGenerator<SendEvent> {
  return openStream(
    `/api/conversations/${conversationId}/messages/${messageId}/edit`,
    { method: 'POST', headers: { 'Content-Type': 'application/json' }, body: JSON.stringify(body) },
    signal,
  )
}
