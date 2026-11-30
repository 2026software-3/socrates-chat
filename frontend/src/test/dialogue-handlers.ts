import { delay, http, HttpResponse } from 'msw'
import { makeDetail, makeMessage } from '@/features/chat/test-data'

const encoder = new TextEncoder()
const first = '如果交換位置，你還會採用同一個判斷標準嗎？'
const second = ' 哪個理由最能支持你的選擇？'
const initialMessages = [
  makeMessage({ id: 'preview-1', role: 'ai', content: '想像你可以扳動拉桿，改變電車前進的方向。你會怎麼選？' }),
  makeMessage({ id: 'preview-2', content: '我會嘗試減少受傷的人數。' }),
  makeMessage({ id: 'preview-3', role: 'ai', content: '人數是唯一的判斷原則嗎？你還會考慮什麼？' }),
  makeMessage({ id: 'preview-4', content: '我也會考慮是誰做出了選擇。' }),
  makeMessage({ id: 'preview-5', role: 'ai', content: '如果你必須親手改變電車的方向，你會怎樣解釋自己的責任？' }),
]
const history = Array.from({ length: 8 }, (_, index) => initialMessages.map((entry) => ({ ...entry, id: `${index}-${entry.id}` }))).flat()
function stream(signal: AbortSignal, scenario: string, sent?: ReturnType<typeof makeMessage>) {
  const body = new ReadableStream<Uint8Array>({
    start(controller) {
      const emit = (event: string, data: object) => controller.enqueue(encoder.encode(`event: ${event}\ndata: ${JSON.stringify(data)}\n\n`))
      if (sent) emit('message', { ...sent, auto_ended: false })
      const timers: ReturnType<typeof setTimeout>[] = []
      const emitFirst = () => emit('delta', { text: first })
      function finish() {
        if (scenario === 'error') emit('error', { code: 'ai_unavailable' })
        else {
          emit('delta', { text: second })
          emit('done', { message_id: 'preview-reply', question_type: 'clarify', stage: 1, suggest_end: false })
        }
        controller.close()
        cancel()
      }
      function advance(event: Event) {
        if (event instanceof CustomEvent && event.detail === 'first') emitFirst()
        else finish()
      }
      function cancel() {
        timers.forEach(clearTimeout)
        window.removeEventListener('dialogue-e2e-advance', advance)
        signal.removeEventListener('abort', cancel)
      }
      signal.addEventListener('abort', cancel, { once: true })
      if (new URLSearchParams(location.search).has('manual-stream')) {
        window.addEventListener('dialogue-e2e-advance', advance)
      } else {
        const slow = scenario === 'stream' || scenario === 'long'
        timers.push(setTimeout(emitFirst, slow ? 1600 : 400))
        timers.push(setTimeout(finish, slow ? 3800 : 1500))
      }
    },
  })
  return new HttpResponse(body, { headers: { 'Content-Type': 'text/event-stream' } })
}

/** Active conversation previews. Imported exclusively by the browser E2E worker. */
export const dialogueHandlers = [
  http.get('/api/conversations/dialogue-:scenario', async ({ params }) => {
    const scenario = String(params.scenario)
    if (scenario === 'loading') await delay(2600)
    if (scenario === 'read-error') return HttpResponse.json({ error: { code: 'internal', request_id: 'dialogue-e2e' } }, { status: 500 })
    const language = scenario === 'es' ? 'es' : scenario === 'en' ? 'en' : 'zh-TW'
    const title = scenario === 'long' ? '合成主題：'.concat('如何在彼此衝突的責任、結果與公共利益之間作出可向他人解釋的選擇？'.repeat(2))
      : language === 'es' ? 'El dilema del tranvía' : language === 'en' ? 'The trolley problem' : '電車難題'
    const messages = scenario === 'empty' ? [] : scenario === 'long' ? history : scenario === 'wrap' ? history.slice(0, 38) : initialMessages
    const id = `dialogue-${scenario}`
    return HttpResponse.json(makeDetail({
      id, title, language, activity_id: 'act-1',
      turn_count: scenario === 'wrap' ? 15 : messages.filter((part) => part.role === 'student').length,
      stage: scenario === 'wrap' ? 3 : 1, converge_ready: scenario === 'wrap',
    }, messages))
  }),
  http.post('/api/conversations/dialogue-:scenario/messages', async ({ params, request }) => {
    const { content } = await request.json() as { content: string }
    return stream(request.signal, String(params.scenario), makeMessage({ id: 'preview-sent', content }))
  }),
  http.post('/api/conversations/e2e-conv-1/messages', async ({ request }) => {
    const { content } = await request.json() as { content: string }
    return stream(request.signal, 'normal', makeMessage({ id: 'preview-sent', content }))
  }),
  http.get('/api/conversations/dialogue-:scenario/stream', ({ request }) => stream(request.signal, 'normal')),
]
