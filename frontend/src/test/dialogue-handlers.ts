import { delay, http, HttpResponse } from 'msw'
import { makeDetail, makeMessage, makeRadar, makeSummary } from '@/features/chat/test-data'
import type { ArgumentNode } from '@/features/chat/argument-tree'
import { recommendationReady } from './recommendations-data'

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
const endedElsewhere = [
  ...initialMessages,
  makeMessage({ id: 'elsewhere-1', content: '我在另一個分頁補上了最後的想法。' }),
  makeMessage({ id: 'elsewhere-2', role: 'ai', content: '謝謝你的思考，討論到此結束。', question_type: 'wrap_up' }),
]
const resultPreviews = ['dialogue-result', 'dialogue-en', 'dialogue-es', 'dialogue-legacy', 'dialogue-partial']
const endPreviews = ['dialogue-alignment', 'dialogue-end', 'dialogue-end-error', 'dialogue-detail-retry', 'dialogue-ended-elsewhere', 'dialogue-shift', 'dialogue-tree-long', ...resultPreviews]
const reference = 'https://example.org/' + 'artwork'.repeat(14)
const alignmentMessages = [
  makeMessage({ id: 'a1', role: 'ai', content: '你同意嗎？' }),
  makeMessage({ id: 's1', content: '我同意。' }),
  makeMessage({ id: 'a2', role: 'ai', content: `為什麼？\n假設兩個人使用相同的工具，他們創作的作品會完全相同嗎？你會如何判斷？\n\n請參考這個例子：\n${reference}` }),
  makeMessage({ id: 's2', content: `我同意。\n但如果創作者只選擇了題目，其他決定都交給工具，還能算是他的作品嗎？\n\n這是我想到的另一個例子：\n${reference}` }),
  makeMessage({ id: 'a3', role: 'ai', content: '哪個決定最重要？' }),
]
const treeRoot: ArgumentNode = {
  id: 'preview-root', kind: 'claim', label: '盡量減少傷害', source_round: 1,
  evidence: '應考量不同選擇可能造成的傷害。', parent: null, relation: null, origin: 'user',
  children: [{
    id: 'preview-reason', kind: 'premise', label: '責任也會影響判斷', source_round: 2,
    evidence: '我也會考慮是誰做出了選擇。', parent: 'preview-root', relation: 'support', origin: 'user', children: [],
  }, {
    id: 'preview-counterexample', kind: 'opposing_proposition', label: '親手改變方向', source_round: 2,
    evidence: '如果你必須親手改變電車的方向，你會怎樣解釋自己的責任？', parent: 'preview-root',
    relation: 'context_only', origin: 'assistant_question_scenario', children: [],
  }],
}

const shiftQuote = '後來我決定不拉桿，因為我不願主動改變方向。'
const shiftMessages = [
  makeMessage({ id: 'shift-q1', role: 'ai', content: '想像你可以扳動拉桿，改變電車前進的方向。你會怎麼選？' }),
  makeMessage({ id: 'shift-1', content: '我會拉桿。' }),
  makeMessage({ id: 'shift-q2', role: 'ai', content: '如果你必須親手改變電車的方向，你會怎樣解釋自己的責任？' }),
  makeMessage({ id: 'shift-2', content: shiftQuote }),
]
const thought = (kind: ArgumentNode['kind'], relation: ArgumentNode['relation'], label: string, round: number, evidence: string, children: ArgumentNode[] = []): ArgumentNode => ({
  id: `TREE-${label}`, kind, label, source_round: round, evidence, parent: 'TREE-parent', relation,
  origin: kind === 'opposing_proposition' ? 'assistant_question_scenario' : 'user', children,
})
const shiftedTree = {
  topic_id: 'TREE', title: '電車難題', node_count: 9, review_status: 'unreviewed',
  original_root: { ...treeRoot, id: 'TREE-H0', label: '原本主張拉桿', evidence: '我會拉桿。', children: [
    thought('premise', 'support', '救下的人比較多', 1, '拉桿可以救下更多人。', [
      thought('rebuttal', 'attack', '人數不能決定一切', 2, '可是人數多，不代表我就可以犧牲另一個人。'),
    ]),
  ] },
  root: { ...treeRoot, id: 'TREE-C0', label: '目前主張不拉桿', source_round: 2, evidence: shiftQuote, children: [
    thought('premise', 'support', '主動改變方向，責任就在我身上', 2, '如果是我拉的，那個人就是因為我才受傷。', [
      thought('precision', 'precision', '袖手旁觀和親手造成不一樣', 2, '沒有動手和親手造成，我覺得不一樣。'),
    ]),
    thought('boundary', 'qualify', '如果沒有人會因此受傷，就可以拉', 2, '除非拉了以後沒有人會受傷。'),
    thought('opposing_proposition', 'context_only', '必須親手改變方向時，怎麼解釋責任', 2, '如果你必須親手改變電車的方向，你會怎樣解釋自己的責任？'),
    thought('independent_judgment', 'reflect', '不行動算不算一種選擇', 2, '我還沒想好，什麼都不做算不算也是選擇。'),
  ] },
  views: [{ status: 'original', root_id: 'TREE-H0' }, { status: 'current', root_id: 'TREE-C0' }],
  transitions: [{ from_root: 'TREE-H0', to_root: 'TREE-C0', source_round: 2, evidence: shiftQuote, label: '從拉桿改為不拉桿' }],
}

// Issue #1343 的示範案例：第 4 回合改變立場，原先的想法有兩層
const trolleyTurn = '我改變立場了，在最初那個電車情境，我現在選擇不拉桿。救更多人仍然有價值，但我更在乎不能主動把無辜者置於原本不會承受的致命風險；人數不能凌駕於這個原則。'
const trolleySaid = [
  '我會拉桿，每個人的生命一樣重要，所以要讓死的人最少。',
  '拉桿和直接把人推下去不一樣，推人是把他當成工具。',
  '可是拉桿也會讓原本安全的人承受致命風險，只說死的人比較少，還不足以證明這樣做是對的。',
  trolleyTurn,
]
const trolleyMessages = trolleySaid.flatMap((content, index) => [
  makeMessage({ id: `trolley-q${index}`, role: 'ai', content: '你會怎麼選？為什麼？' }),
  makeMessage({ id: `trolley-${index}`, content }),
])
const trolleyTree = {
  topic_id: 'TREE', title: '電車難題', node_count: 9, review_status: 'unreviewed',
  original_root: { ...treeRoot, id: 'TREE-H0', label: '原立場：拉下拉桿', evidence: trolleySaid[0]!, children: [
    thought('premise', 'support', '生命權重相同，應減少死亡總數', 1, trolleySaid[0]!, [
      thought('rebuttal', 'attack', '減少死亡不足以證明正當性', 3, trolleySaid[2]!),
    ]),
    thought('claim', 'support', '轉向與直接推人具有道德差異', 2, trolleySaid[1]!, [
      thought('premise', 'support', '不應將無辜者當作工具', 2, trolleySaid[1]!),
      thought('rebuttal', 'attack', '拉桿也會使安全者承受致命風險', 3, trolleySaid[2]!),
    ]),
  ] },
  root: { ...treeRoot, id: 'TREE-C0', label: '目前立場：不拉桿', source_round: 4, evidence: trolleyTurn, children: [
    thought('premise', 'support', '不應主動使無辜者承受致命風險', 4, trolleyTurn),
    thought('boundary', 'qualify', '無人被額外置險時才考慮死亡人數', 4, trolleyTurn),
  ] },
  views: [{ status: 'original', root_id: 'TREE-H0' }, { status: 'current', root_id: 'TREE-C0' }],
  transitions: [{ from_root: 'TREE-H0', to_root: 'TREE-C0', source_round: 4, evidence: trolleyTurn, label: '重新衡量減少死亡與避免額外致命風險後，改為不拉桿' }],
}

// 150 個想法、30 個並排、15 層深，原句很長：用來確認大樹仍能操作
const chain = (depth: number): ArgumentNode[] => depth === 0 ? [] : [
  thought(depth % 5 === 0 ? 'independent_judgment' : 'premise', depth % 5 === 0 ? 'reflect' : 'support', `往下想的第 ${16 - depth} 層`, 2, `${shiftQuote}\n`.repeat(12), chain(depth - 1)),
]
const largeTree = {
  topic_id: 'TREE', title: '電車難題', node_count: 150, review_status: 'unreviewed',
  root: { ...treeRoot, children: Array.from({ length: 30 }, (_, i) => thought('premise', 'support', `第 ${i + 1} 個理由${i % 4 === 0 ? '，而且說明寫得比較長，會換成好幾行' : ''}`, 2, shiftQuote,
    i === 0 ? chain(14) : Array.from({ length: i <= 18 ? 4 : i <= 29 ? 3 : 0 }, (_, j) => thought('precision', 'precision', `補充 ${i + 1}-${j + 1}`, 2, shiftQuote)))) },
}

// 對話很長、想法很多：確認能捲到很後面的回合，也能捲回清單下方的想法
const longTree = {
  topic_id: 'TREE', title: '電車難題', node_count: 16, review_status: 'unreviewed',
  root: { ...treeRoot, children: [
    ...Array.from({ length: 14 }, (_, i) => thought('premise', 'support', `第 ${i + 1} 個理由`, 1, '我會嘗試減少受傷的人數。')),
    thought('premise', 'support', '後來才說的理由', 14, '我也會考慮是誰做出了選擇。'),
  ] },
}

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
          emit('done', { message_id: 'preview-reply', question_type: 'clarify', suggest_end: false })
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
    const messages = scenario === 'alignment' ? alignmentMessages
      : scenario === 'shift' ? shiftMessages : scenario === 'tree-trolley' ? trolleyMessages : scenario === 'empty' ? [] : scenario === 'tree-empty' ? initialMessages.slice(0, 1) : scenario === 'long' || scenario === 'tree-long' ? history : scenario === 'wrap' ? history.slice(0, 38)
      : scenario === 'ended-elsewhere' && sessionStorage.getItem('dialogue-ended-elsewhere') === 'ended' ? endedElsewhere : initialMessages
    const id = `dialogue-${scenario}`
    const ended = scenario === 'shift' || scenario.startsWith('tree-') || (endPreviews.includes(id) && sessionStorage.getItem(id) === 'ended')
    if (ended && scenario === 'detail-retry' && !sessionStorage.getItem('detail-failed')) {
      sessionStorage.setItem('detail-failed', '1')
      return HttpResponse.json({ error: { code: 'internal', request_id: 'detail-e2e' } }, { status: 500 })
    }
    if (ended && scenario === 'ended-elsewhere' && sessionStorage.getItem('elsewhere-detail-fails')) {
      sessionStorage.removeItem('elsewhere-detail-fails')
      return HttpResponse.json({ error: { code: 'internal', request_id: 'detail-e2e' } }, { status: 500 })
    }
    const showResults = ended && resultPreviews.includes(id)
    return HttpResponse.json(makeDetail({
      id, title, language, activity_id: scenario === 'detail-retry' ? null : 'act-1',
      ...(ended ? { status: 'ended', ended_at: '2026-03-05T09:00:00Z' } : {}),
      turn_count: scenario === 'wrap' ? 15 : messages.filter((part) => part.role === 'student').length,
      ...(showResults ? { classroom_name: '合成 A 班', conversation_number: 3 } : {}),
      converge_ready: scenario === 'wrap',
    }, messages))
  }),
  http.get('/api/conversations/dialogue-tree-:state/argument-tree', ({ params }) => HttpResponse.json({
    status: ['single', 'large', 'long', 'trolley'].includes(String(params.state)) ? 'ready' : params.state === 'quota' ? 'missing' : params.state === 'failed' && !sessionStorage.getItem('tree-retried') ? 'failed' : 'pending',
    tree: params.state === 'single' ? { topic_id: 'TREE', title: '電車難題', node_count: 1, review_status: 'unreviewed', root: { ...treeRoot, children: [] } } : params.state === 'large' ? largeTree : params.state === 'long' ? longTree : params.state === 'trolley' ? trolleyTree : null,
    prompt_version: null, completed_at: null,
  })),
  http.post('/api/conversations/dialogue-tree-:state/argument-tree', ({ params }) => {
    if (params.state === 'quota') return HttpResponse.json({ error: { code: 'ai_usage_exceeded', request_id: 'dialogue-e2e' } }, { status: 429 })
    sessionStorage.setItem('tree-retried', '1')
    return HttpResponse.json({ status: 'pending', tree: null, prompt_version: null, completed_at: null }, { status: 202 })
  }),
  ...endPreviews.flatMap((id) => {
    const path = `/api/conversations/${id}`
    const summary = makeSummary({
      ...(resultPreviews.includes(id) ? {
        claim: '選擇傷害較少的方案，也要為自己的決定負責。',
        starting_point: id === 'dialogue-legacy' ? null : '救下更多人是我最初的考量。',
        key_question: id === 'dialogue-legacy' || id === 'dialogue-partial' ? null : '人數是唯一的判斷原則嗎？',
        take_away_question: id === 'dialogue-legacy' ? null : '如果選擇不行動，我們仍要為結果負責嗎？',
      } : {}),
      stance: id === 'dialogue-shift' ? '不拉桿' : '合成立場：減少傷害', reasons: '合成理由：同時考量責任。',
    })
    return [
      http.post(`${path}/end`, () => {
        if (id.endsWith('-error')) return HttpResponse.json({ error: { code: 'reply_in_progress', request_id: 'dialogue-e2e' } }, { status: 409 })
        sessionStorage.setItem(id, 'ended')
        return HttpResponse.json(summary, { status: 202 })
      }),
      http.get(`${path}/summary`, () => HttpResponse.json(id === 'dialogue-detail-retry'
        ? makeSummary({ claim: null, stance: null, reasons: null })
        : summary)),
      http.get(`${path}/radar`, () => HttpResponse.json(makeRadar())),
      http.get(`${path}/argument-tree`, () => HttpResponse.json({
        status: 'ready', tree: id === 'dialogue-shift' ? shiftedTree : { topic_id: 't1', title: '電車難題', node_count: 3, review_status: 'ready', root: treeRoot },
        prompt_version: 'preview', completed_at: '2026-03-05T09:00:00Z',
      })),
    ]
  }),
  ...resultPreviews.map((id) => http.get(`/api/conversations/${id}/recommendations`, () =>
    HttpResponse.json(recommendationReady))),
  http.post('/api/conversations/dialogue-:scenario/messages', async ({ params, request }) => {
    const { content } = await request.json() as { content: string }
    if (params.scenario === 'ended-elsewhere' && content.includes('沒有送成功')) {
      sessionStorage.setItem('dialogue-ended-elsewhere', 'ended')
      return HttpResponse.json({ error: { code: 'conversation_ended', request_id: 'dialogue-e2e' } }, { status: 409 })
    }
    return stream(request.signal, String(params.scenario), makeMessage({ id: 'preview-sent', content }))
  }),
  http.post('/api/conversations/e2e-conv-1/messages', async ({ request }) => {
    const { content } = await request.json() as { content: string }
    return stream(request.signal, 'normal', makeMessage({ id: 'preview-sent', content }))
  }),
  http.post('/api/conversations/dialogue-:scenario/stream', ({ request }) => stream(request.signal, 'normal')),
  http.post('/api/conversations/dialogue-:scenario/messages/:messageId/edit', async ({ params, request }) => {
    if (params.scenario === 'changed') {
      return HttpResponse.json({ error: { code: 'conversation_changed', request_id: 'dialogue-e2e' } }, { status: 409 })
    }
    const { content } = await request.json() as { content: string }
    return stream(request.signal, String(params.scenario), makeMessage({ id: String(params.messageId), content }))
  }),
]
