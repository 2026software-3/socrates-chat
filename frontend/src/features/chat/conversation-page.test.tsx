import { act, screen, waitFor, within } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { http, HttpResponse } from 'msw'
import { Link, Route, Routes } from 'react-router'
import { describe, expect, it, onTestFinished, vi } from 'vitest'
import { ConversationPage } from '@/features/chat/conversation-page'
import * as renderer from '@/components/vedute/companion/load-view'
import { defaultOutfit } from '@/components/vedute/companion/parts-index'
import { pickGuidingQuestion } from '@/features/chat/guiding-question'
import { makeDetail, makeMessage, makeRadar, makeRadarState, makeSummary } from '@/features/chat/test-data'
import { recommendationReady } from '@/test/recommendations-data'
import { useI18n } from '@/i18n'
import type { Lang } from '@/i18n/define'
import { formatDate } from '@/lib/format'
import type { ConversationDetail, StreamDone, SummaryView } from '@/lib/types'
import { apiError, makeMe, mockMe, renderApp } from '@/test/render'
import { server } from '@/test/server'

const enc = new TextEncoder()

function sse(...frames: string[]) {
  const body = new ReadableStream<Uint8Array>({
    start(c) {
      for (const f of frames) c.enqueue(enc.encode(f))
      c.close()
    },
  })
  return new HttpResponse(body, { headers: { 'Content-Type': 'text/event-stream' } })
}
const delta = (text: string) => `event: delta\ndata: ${JSON.stringify({ text })}\n\n`
const doneFrame = (over: Partial<StreamDone> = {}) =>
  `event: done\ndata: ${JSON.stringify({ message_id: 'ai-new', question_type: 'secret_type', suggest_end: false, ...over })}\n\n`
const errorFrame = (code: string) => `event: error\ndata: ${JSON.stringify({ code })}\n\n`

const sentMessage = (auto_ended = false) => ({
  ...makeMessage({ id: 'srv-1', content: '新的想法' }),
  auto_ended,
})

const messageFrame = (auto_ended = false) =>
  `event: message\ndata: ${JSON.stringify(sentMessage(auto_ended))}\n\n`
const postSse = (...frames: string[]) => sse(messageFrame(), ...frames)

function mockDetail(detail: ConversationDetail | ReturnType<typeof apiError>) {
  server.use(http.get('/api/conversations/c1', () => ('messages' in detail ? HttpResponse.json(detail) : detail)))
}

function mockSummaries(...list: SummaryView[]) {
  let i = 0
  const calls = { count: 0 }
  server.use(
    http.get('/api/conversations/c1/summary', () => {
      calls.count += 1
      return HttpResponse.json(list[Math.min(i++, list.length - 1)])
    }),
  )
  return calls
}

function SwitchToEnglish() {
  const { setLang } = useI18n()
  return <button type="button" onClick={() => setLang('en')}>switch-en</button>
}

function renderPage(opts: { lang?: Lang; route?: string } = {}) {
  mockMe(makeMe({ student: true }, { language: opts.lang ?? 'zh-TW' }))
  return renderApp(
    <>
      <SwitchToEnglish />
      <Routes>
        <Route path="/conversations/:id" element={<ConversationPage pollMs={5} maxPollMs={400} />} />
      </Routes>
    </>,
    { route: opts.route ?? '/conversations/c1', lang: opts.lang },
  )
}

async function send(text: string) {
  const input = await screen.findByRole('textbox', { name: '訊息輸入' })
  await userEvent.type(input, text)
  await userEvent.click(screen.getByRole('button', { name: '送出' }))
}

describe('desktop dialogue portrait', () => {
  function openDesktop() {
    const media = vi.spyOn(window, 'matchMedia').mockImplementation(query => ({
      matches: query === '(min-width: 1024px)', media: query, onchange: null,
      addEventListener: vi.fn(), removeEventListener: vi.fn(), addListener: vi.fn(), removeListener: vi.fn(), dispatchEvent: vi.fn(),
    }))
    onTestFinished(() => media.mockRestore())
    mockDetail(makeDetail())
    renderPage()
  }

  it('draws the active outfit once and releases the renderer after capturing the still', async () => {
    const view = { equip: vi.fn(), draw: vi.fn(), dispose: vi.fn() }
    const load = vi.spyOn(renderer, 'loadView').mockResolvedValue({ createView: () => view })
    const capture = vi.spyOn(HTMLCanvasElement.prototype, 'toDataURL').mockReturnValue('data:image/png;base64,AA==')
    onTestFinished(() => { load.mockRestore(); capture.mockRestore() })
    const selected = { ...defaultOutfit, hat: 'mortarboard' }
    server.use(http.get('/api/outfits', () => HttpResponse.json([
      { ...defaultOutfit, number: 1, active: false },
      { ...selected, number: 2, active: true },
      { ...defaultOutfit, number: 3, active: false },
    ])))
    openDesktop()
    await waitFor(() => expect(document.querySelector('.dialogue-portrait img')).toHaveAttribute('src', 'data:image/png;base64,AA=='))
    expect(view.equip).toHaveBeenCalledWith(expect.objectContaining(selected))
    expect(view.draw).toHaveBeenCalledTimes(1)
    expect(view.dispose).toHaveBeenCalledTimes(1)
    expect(document.querySelector('.dialogue-portrait canvas')).toBeNull()
  })

  it('shows only a skeleton while the outfit loads and leaves the input usable', async () => {
    let finish!: () => void
    const pending = new Promise<void>(resolve => { finish = resolve })
    onTestFinished(finish)
    server.use(http.get('/api/outfits', async () => {
      await pending
      return apiError(500, 'internal')
    }))
    openDesktop()
    expect(await screen.findByRole('textbox', { name: '訊息輸入' })).toBeEnabled()
    expect(document.querySelector('.dialogue-portrait .vedute-skeleton')).toBeVisible()
    expect(document.querySelector('.dialogue-portrait img')).toBeNull()
    finish()
    await waitFor(() => expect(document.querySelector('.dialogue-portrait img')).toHaveAttribute('src', expect.stringContaining('companion-default-dialogue')))
  })

  it('keeps the conversation usable when the active outfit cannot be read', async () => {
    const load = vi.spyOn(renderer, 'loadView')
    onTestFinished(() => load.mockRestore())
    server.use(http.get('/api/outfits', () => apiError(500, 'internal')))
    openDesktop()
    await waitFor(() => expect(document.querySelector('.dialogue-portrait img')).toHaveAttribute('src', expect.stringContaining('companion-default-dialogue')))
    expect(load).not.toHaveBeenCalled()
    expect(screen.getByRole('textbox', { name: '訊息輸入' })).toBeEnabled()
  })

  it('releases the renderer and uses the default picture if drawing fails', async () => {
    const view = { equip: vi.fn(), draw: vi.fn(() => { throw new Error('context lost') }), dispose: vi.fn() }
    const load = vi.spyOn(renderer, 'loadView').mockResolvedValue({ createView: () => view })
    onTestFinished(() => load.mockRestore())
    openDesktop()
    await waitFor(() => expect(document.querySelector('.dialogue-portrait img')).toHaveAttribute('src', expect.stringContaining('companion-default-dialogue')))
    expect(view.dispose).toHaveBeenCalledTimes(1)
  })
})

describe('ConversationPage: opening line', () => {
  const questions = ['問題一：你的前提是什麼？', '問題二：有沒有反例？', '問題三：誰該負責？']

  async function opening() {
    await screen.findByRole('heading', { name: '合成題目：電車難題' })
    return screen.getByTestId('opening')
  }

  it('has Socrates say exactly one guiding question as the first message, not under the title', async () => {
    mockDetail(makeDetail({ guiding_questions: questions }, []))
    renderPage()
    const bubble = await opening()
    expect(within(bubble).getByText('蘇格拉底')).toBeInTheDocument()
    expect(questions.filter((q) => within(bubble).queryByText(q))).toHaveLength(1)
    expect(questions.filter((q) => screen.queryAllByText(q).length > 0)).toHaveLength(1)
    expect(screen.queryAllByText(questions.find((q) => within(bubble).queryByText(q))!)).toHaveLength(1)
    expect(screen.queryByTestId('guiding-question')).not.toBeInTheDocument()
  })

  it('opens with the same question every time the same conversation is opened', async () => {
    mockDetail(makeDetail({ guiding_questions: questions }, []))
    const first = renderPage()
    const before = (await opening()).textContent
    first.unmount()
    renderPage()
    expect((await opening()).textContent).toBe(before)
  })

  it('falls back to a general opening when the topic has no guiding questions', async () => {
    mockDetail(makeDetail({ guiding_questions: [] }, []))
    renderPage()
    expect(within(await opening()).getByText('說說你對這個題目的第一個想法吧。')).toBeInTheDocument()
  })

  it('uses the conversation language, not the interface language', async () => {
    mockDetail(makeDetail({ language: 'en', guiding_questions: [] }, []))
    renderPage({ lang: 'es' })
    expect(within(await screen.findByTestId('opening')).getByText('Share your first thought about this topic.')).toBeInTheDocument()
  })

  it('does not count as a round', async () => {
    mockDetail(makeDetail({ guiding_questions: questions }, []))
    renderPage()
    await opening()
    expect(screen.getByText('回合：0')).toBeInTheDocument()
  })

  it('stays above the conversation once the student has replied', async () => {
    mockDetail(makeDetail({ guiding_questions: questions }, [makeMessage({ id: 'm1', content: '我的想法' })]))
    renderPage()
    const bubble = await opening()
    const student = await screen.findByText('我的想法')
    expect(bubble.compareDocumentPosition(student) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy()
  })
})

describe('pickGuidingQuestion', () => {
  it('is deterministic per conversation id and spreads across ids', () => {
    const qs = ['a', 'b', 'c', 'd', 'e']
    expect(pickGuidingQuestion('conv-1', qs)).toBe(pickGuidingQuestion('conv-1', qs))
    const picked = new Set(Array.from({ length: 40 }, (_, i) => pickGuidingQuestion(`conv-${i}`, qs)))
    expect(picked.size).toBeGreaterThan(1)
    expect(pickGuidingQuestion('conv-1', [])).toBeNull()
  })

  // 後端 backend/src/chat/opening.rs 要告訴 AI 畫面上問的是哪一題，兩邊的測試用同一組對照值
  it.each([
    ['00000000-0000-0000-0000-000000000000', 'Q3', 'Q1'],
    ['0b8f5c1e-3a52-4d0b-9c57-6f1de2a4b7c3', 'Q3', 'Q3'],
    ['7d9a2f64-51be-4c0e-8f3a-c21b90e6d458', 'Q1', 'Q3'],
    ['f47ac10b-58cc-4372-a567-0e02b2c3d479', 'Q3', 'Q2'],
  ])('picks the same question as the backend for %s', (id, ofFive, ofThree) => {
    const qs = ['Q1', 'Q2', 'Q3', 'Q4', 'Q5']
    expect(pickGuidingQuestion(id, qs)).toBe(ofFive)
    expect(pickGuidingQuestion(id, qs.slice(0, 3))).toBe(ofThree)
  })
})

describe('ConversationPage: loading', () => {


  it('announces loading once and marks the conversation skeleton busy', async () => {
    let finishLoading!: () => void
    const pending = new Promise<void>((resolve) => { finishLoading = resolve })
    onTestFinished(finishLoading)
    server.use(http.get('/api/conversations/c1', async () => {
      await pending
      return HttpResponse.json(makeDetail())
    }))
    const { container } = renderPage()
    expect(await screen.findByRole('status')).toHaveTextContent('載入中')
    const busy = container.querySelector('[aria-busy="true"]')
    expect(busy?.querySelector('.vedute-skeleton')).toHaveAttribute('aria-hidden', 'true')
    finishLoading()
    expect(await screen.findByRole('heading', { name: '合成題目：電車難題' })).toBeInTheDocument()
    expect(busy).not.toBeInTheDocument()
    await waitFor(() => expect(container.querySelector('.vedute-skeleton')).not.toBeInTheDocument())
  })

  it('keeps the empty-state guidance inside the conversation log and the input available', async () => {
    mockDetail(makeDetail({ turn_count: 0 }, []))
    renderPage()
    const log = await screen.findByRole('log', { name: '對話內容' })
    expect(screen.getByRole('heading', { name: '對話紀錄' })).toBeInTheDocument()
    expect(within(log).getByText('說說你對這個題目的第一個想法吧。')).toBeVisible()
    expect(screen.getByRole('textbox', { name: '訊息輸入' })).toBeEnabled()
  })

  it('shows the round without any stage indicator', async () => {
    mockDetail(makeDetail({ turn_count: 1 }))
    const { container } = renderPage()
    await screen.findByRole('heading', { name: '合成題目：電車難題' })
    expect(screen.getByText('回合：1')).toBeVisible()
    expect(container.querySelector('[data-vedute-stage-scale]')).toBeNull()
    expect(screen.queryByText(/^(釐清|論證|挑戰)$/)).not.toBeInTheDocument()
  })

  it('shows the saved last AI message in full at once, without replaying or re-announcing it', async () => {
    const last = '你還有其他理由嗎？'
    mockDetail(makeDetail({}, [
      makeMessage({ id: 'student', content: '第一個理由' }),
      makeMessage({ id: 'ai-last', role: 'ai', content: last }),
    ]))
    renderPage()
    const log = await screen.findByRole('log')
    const message = within(log).getByText(last).closest('[data-role="ai"]')
    expect(message).not.toHaveAttribute('aria-busy')
    expect(screen.queryByText(`蘇格拉底: ${last}`)).not.toBeInTheDocument()
  })

  it('hides the entries whose data does not exist yet while the conversation is active', async () => {
    mockDetail(makeDetail())
    renderPage()
    await screen.findByRole('log')
    expect(screen.queryByRole('button', { name: '搜尋' })).not.toBeInTheDocument()
    expect(screen.queryByRole('button', { name: /思考脈絡/ })).not.toBeInTheDocument()
    expect(screen.queryByRole('heading', { name: '思考脈絡' })).not.toBeInTheDocument()
  })

  it('marks exactly the last completed AI question as awaiting an answer', async () => {
    mockDetail(makeDetail({}, [
      makeMessage({ id: 'ai-old', role: 'ai', content: '先前的問題' }),
      makeMessage({ id: 'student', content: '第一個理由' }),
      makeMessage({ id: 'ai-last', role: 'ai', content: '你還有其他理由嗎？' }),
    ]))
    renderPage()
    const log = await screen.findByRole('log')
    expect(within(log).getAllByText('待回答')).toHaveLength(1)
    expect(within(log).getByText('待回答').closest('[data-role="ai"]')).toHaveTextContent('你還有其他理由嗎？')
  })

  it('shows the topic, status and the loaded history', async () => {
    mockDetail(makeDetail())
    renderPage()
    expect(await screen.findByRole('heading', { name: '合成題目：電車難題' })).toBeInTheDocument()
    expect(screen.queryByText('合成描述：該不該扳動拉桿？')).not.toBeInTheDocument()
    expect(screen.getByText('進行中')).toBeInTheDocument()
    expect(screen.getByText('我認為應該扳動拉桿。')).toBeInTheDocument()
    expect(screen.getByText('你說的「應該」是依據什麼原則呢？')).toBeInTheDocument()
    expect(screen.getByRole('textbox', { name: '訊息輸入' })).toBeInTheDocument()
    expect(screen.getByText('回合：1')).toBeInTheDocument()
  })

  it('keeps the privacy notice behind a lock icon that opens on tap or focus', async () => {
    mockDetail(makeDetail())
    renderPage()
    const notice = '教師可查看已結束的活動對話、學習總結和已產生的邏輯樹。個人練習不開放。'
    const lock = await screen.findByRole('button', { name: '隱私說明' })
    expect(lock).toHaveAttribute('data-vedute-info-hint', 'privacy')
    expect(screen.queryByText(notice)).not.toBeInTheDocument()
    await userEvent.click(lock)
    expect(await screen.findByRole('tooltip')).toHaveTextContent(notice)
  })

  it('puts the privacy lock and a more menu with the report link beside “end discussion” (#1025)', async () => {
    mockDetail(makeDetail())
    renderPage()
    const end = await screen.findByRole('button', { name: '結束討論' })
    const cluster = end.parentElement?.parentElement as HTMLElement
    expect(within(cluster).getByRole('button', { name: '隱私說明' })).toBeInTheDocument()
    expect(screen.queryByRole('link', { name: '回報此對話的問題' })).not.toBeInTheDocument()
    await userEvent.click(within(cluster).getByRole('button', { name: '更多操作' }))
    expect(await screen.findByRole('menuitem', { name: '回報此對話的問題' })).toBeInTheDocument()
  })

  it('counts a follow-up the server did not count as a turn only once, as the server does after a refresh', async () => {
    mockDetail(
      makeDetail({ turn_count: 1 }, [
        makeMessage({ id: 'm1', role: 'student', content: '甲' }),
        makeMessage({ id: 'm2', role: 'student', content: '乙' }),
        makeMessage({ id: 'm3', role: 'ai', content: '回覆', question_type: 'clarify' }),
      ]),
    )
    renderPage()
    expect(await screen.findByText('乙')).toBeInTheDocument()
    expect(screen.getByText('回合：1')).toBeInTheDocument()
  })

  it('never shows question_type or other metadata', async () => {
    mockDetail(makeDetail())
    renderPage()
    await screen.findByText('你說的「應該」是依據什麼原則呢？')
    expect(screen.queryByText('clarify')).not.toBeInTheDocument()
  })

  it('shows "not found" for a 404 (also means not yours)', async () => {
    mockDetail(apiError(404, 'not_found'))
    renderPage()
    expect(await screen.findByText('找不到這場對話，或它不屬於你。')).toBeInTheDocument()
    expect(screen.getByRole('link', { name: '回到我的對話' })).toHaveAttribute('href', '/conversations')
  })

  it('shows a translated error with retry for other failures', async () => {
    mockDetail(apiError(500, 'internal'))
    renderPage()
    const alert = await screen.findByRole('alert')
    expect(within(alert).getByText('系統發生錯誤，請稍後再試。')).toBeInTheDocument()
    expect(alert).toHaveAttribute('data-kind', 'error')
    mockDetail(makeDetail())
    await userEvent.click(screen.getByRole('button', { name: '重試' }))
    expect(await screen.findByRole('heading', { name: '合成題目：電車難題' })).toBeInTheDocument()
  })

  it('drops the previous conversation when the route param changes', async () => {
    mockDetail(makeDetail())
    server.use(http.get('/api/conversations/c2', () => apiError(404, 'not_found')))
    mockMe(makeMe({ student: true }))
    renderApp(
      <Routes>
        <Route
          path="/conversations/:id"
          element={
            <>
              <Link to="/conversations/c2">go</Link>
              <ConversationPage />
            </>
          }
        />
      </Routes>,
      { route: '/conversations/c1' },
    )
    await screen.findByRole('heading', { name: '合成題目：電車難題' })
    await userEvent.click(screen.getByRole('link', { name: 'go' }))
    expect(await screen.findByText('找不到這場對話，或它不屬於你。')).toBeInTheDocument()
    expect(screen.queryByRole('heading', { name: '合成題目：電車難題' })).not.toBeInTheDocument()
  })

  it('renders the chat labels in Spanish', async () => {
    mockDetail(makeDetail())
    renderPage({ lang: 'es' })
    expect(await screen.findByRole('textbox', { name: 'Escribir mensaje' })).toBeInTheDocument()
    expect(screen.queryByText('Aclarar')).not.toBeInTheDocument()
  })

  it('translates the labels to the active language', async () => {
    mockDetail(makeDetail())
    renderPage({ lang: 'en' })
    expect(await screen.findByText('In progress')).toBeInTheDocument()
    expect(screen.queryByText('Challenge')).not.toBeInTheDocument()
    expect(screen.getByRole('textbox', { name: 'Message input' })).toBeInTheDocument()
  })
})

describe('ConversationPage: sending', () => {
  it('POSTs the message then renders the streamed reply', async () => {
    mockDetail(makeDetail())
    const posts: unknown[] = []
    server.use(
      http.post('/api/conversations/c1/messages', async ({ request }) => {
        posts.push(await request.json())
        return postSse(delta('那你'), delta('為什麼這樣想？'), doneFrame())
      }),
    )
    renderPage()
    await send('新的想法')
    expect(await screen.findByText('那你為什麼這樣想？')).toBeInTheDocument()
    expect(screen.getByText('新的想法')).toBeInTheDocument()
    expect(posts).toEqual([{ content: '新的想法', source: 'text', language: 'zh-TW' }])
    expect(screen.queryByRole('list', { name: '追問階段' })).not.toBeInTheDocument()
    expect(screen.queryByText('secret_type')).not.toBeInTheDocument()
    expect(screen.getByRole('textbox', { name: '訊息輸入' })).toHaveValue('')
  })

  it('keeps a message over 4000 characters and does not send it, by button or Enter', async () => {
    mockDetail(makeDetail())
    const posts: unknown[] = []
    server.use(http.post('/api/conversations/c1/messages', async ({ request }) => {
      posts.push(await request.json())
      return postSse(delta('為什麼？'), doneFrame())
    }))
    renderPage()
    const input = await screen.findByRole('textbox', { name: '訊息輸入' })
    await userEvent.click(input)
    await userEvent.paste('字'.repeat(4001))
    expect(await screen.findByText('目前 4001 字，最多 4000 字，請縮短後再送出。')).toBeInTheDocument()
    expect(screen.getByRole('button', { name: '送出' })).toBeDisabled()
    await userEvent.keyboard('{Enter}')
    expect(posts).toEqual([])
    expect((input as HTMLTextAreaElement).value.trim()).toBe('字'.repeat(4001))
  })

  it('does not send an empty message', async () => {
    mockDetail(makeDetail())
    renderPage()
    await screen.findByRole('textbox', { name: '訊息輸入' })
    // 空白時送出鈕的位置是「切換到語音對話」，沒有可以按的送出（#1025）
    expect(screen.queryByRole('button', { name: '送出' })).not.toBeInTheDocument()
    expect(screen.getByRole('button', { name: '切換到語音對話' })).toBeInTheDocument()
  })

  it('shows a translated error when the message is rejected, and keeps the conversation usable', async () => {
    mockDetail(makeDetail())
    server.use(http.post('/api/conversations/c1/messages', () => apiError(409, 'reply_in_progress')))
    renderPage()
    await send('新的想法')
    expect(await screen.findByText('蘇格拉底正在回覆，請稍候。')).toBeInTheDocument()
    expect(screen.getByRole('button', { name: '重試' })).toBeInTheDocument()
  })

  it('blocks a new message while the previous one failed, so an unsaved message is never followed by another', async () => {
    mockDetail(makeDetail())
    let posts = 0
    server.use(
      http.post('/api/conversations/c1/messages', () => {
        posts += 1
        return posts === 1 ? apiError(409, 'reply_in_progress') : postSse(delta('補上'), doneFrame())
      }),
    )
    renderPage()
    await send('第一則')
    await screen.findByText('蘇格拉底正在回覆，請稍候。')
    expect(screen.getByRole('textbox', { name: '訊息輸入' })).toBeDisabled()
    expect(screen.getByText('請先重試上一則訊息，再繼續輸入。')).toBeInTheDocument()
    await userEvent.click(screen.getByRole('button', { name: '重試' }))
    expect(await screen.findByText('補上')).toBeInTheDocument()
    expect(posts).toBe(2)
    await waitFor(() => expect(screen.getByRole('textbox', { name: '訊息輸入' })).toBeEnabled())
  })

  it('switches to the read-only ended view when the AI closes the discussion', async () => {
    mockDetail(makeDetail())
    server.use(
      http.post('/api/conversations/c1/messages', () =>
        postSse(delta('謝謝你的討論。'), doneFrame({ ended: true })),
      ),
    )
    mockSummaries(makeSummary())
    renderPage()
    await send('我的想法')
    expect(await screen.findByText('合成立場：支持扳動拉桿')).toBeInTheDocument()
    const summary = screen.getByRole('region', { name: 'AI 學習總結' })
    expect(within(summary).queryByRole('list', { name: '追問階段' })).not.toBeInTheDocument()
    expect(screen.getByText('這場對話已結束，只能閱讀。')).toBeInTheDocument()
    expect(screen.queryByRole('textbox', { name: '訊息輸入' })).not.toBeInTheDocument()
  })

  it('switches to the read-only ended view when sending hits conversation_ended', async () => {
    mockDetail(makeDetail())
    server.use(http.post('/api/conversations/c1/messages', () => apiError(409, 'conversation_ended')))
    mockSummaries(makeSummary())
    renderPage()
    await send('新的想法')
    expect(await screen.findByText('合成立場：支持扳動拉桿')).toBeInTheDocument()
    expect(screen.getByText('這場對話已結束，只能閱讀。')).toBeInTheDocument()
    expect(screen.queryByRole('textbox', { name: '訊息輸入' })).not.toBeInTheDocument()
    expect(screen.queryByRole('button', { name: '重試' })).not.toBeInTheDocument()
  })

  it('switches to the ended view when the stream reports conversation_ended', async () => {
    mockDetail(makeDetail())
    server.use(
      http.post('/api/conversations/c1/messages', () => postSse(errorFrame('conversation_ended'))),
    )
    mockSummaries(makeSummary())
    renderPage()
    await send('新的想法')
    expect(await screen.findByText('合成立場：支持扳動拉桿')).toBeInTheDocument()
    expect(screen.queryByRole('textbox', { name: '訊息輸入' })).not.toBeInTheDocument()
  })

  it('retains partial text with the error and replaces both after a successful retry', async () => {
    mockDetail(makeDetail())
    let streams = 0
    let reply!: ReadableStreamDefaultController<Uint8Array>
    const body = new ReadableStream<Uint8Array>({ start(c) { reply = c } })
    server.use(
      http.post('/api/conversations/c1/messages', () => {
        reply.enqueue(enc.encode(messageFrame() + delta('寫到一半')))
        return new HttpResponse(body, { headers: { 'Content-Type': 'text/event-stream' } })
      }),
      http.post('/api/conversations/c1/stream', () => {
        streams += 1
        return sse(delta('完整的回覆'), doneFrame())
      }),
    )
    renderPage()
    await send('新的想法')
    // 先等文字逐字顯示完，再讓串流中斷
    expect(await screen.findByText('寫到一半')).toBeInTheDocument()
    reply.enqueue(enc.encode(errorFrame('ai_unavailable')))
    reply.close()
    expect(await screen.findByText('AI 暫時無法回覆。')).toBeInTheDocument()
    expect(screen.getByText('寫到一半')).toBeInTheDocument()
    await userEvent.click(screen.getByRole('button', { name: '重試' }))
    expect(await screen.findByText('完整的回覆')).toBeInTheDocument()
    expect(screen.queryByText('寫到一半')).not.toBeInTheDocument()
    expect(screen.queryByText('AI 暫時無法回覆。')).not.toBeInTheDocument()
    expect(screen.queryByText('回覆中斷')).not.toBeInTheDocument()
  })

  it('ignores a malformed done frame: the reply stays complete', async () => {
    mockDetail(makeDetail())
    server.use(
      http.post('/api/conversations/c1/messages', () => postSse(delta('完整回覆'), 'event: done\ndata: oops\n\n')),
    )
    renderPage()
    await send('新的想法')
    expect(await screen.findByText('完整回覆')).toBeInTheDocument()
    expect(screen.queryByRole('button', { name: '重試' })).not.toBeInTheDocument()
  })

  it('keeps the transcript navigable without a second live announcement channel', async () => {
    mockDetail(makeDetail())
    renderPage()
    const log = await screen.findByRole('log', { name: '對話內容' })
    expect(log).toHaveAttribute('aria-live', 'off')
    expect(within(log).getByText('你說的「應該」是依據什麼原則呢？')).toBeInTheDocument()
  })

  it('ai_unavailable shows an error with retry; retrying only re-opens the stream (no second POST)', async () => {
    mockDetail(makeDetail())
    let posts = 0
    let streams = 0
    server.use(
      http.post('/api/conversations/c1/messages', () => {
        posts += 1
        return postSse(errorFrame('ai_unavailable'))
      }),
      http.post('/api/conversations/c1/stream', () => {
        streams += 1
        return sse(delta('第二次成功'), doneFrame())
      }),
    )
    renderPage()
    await send('新的想法')
    expect(await screen.findByText('AI 暫時無法回覆。')).toBeInTheDocument()
    await userEvent.click(screen.getByRole('button', { name: '重試' }))
    expect(await screen.findByText('第二次成功')).toBeInTheDocument()
    expect(posts).toBe(1)
    expect(streams).toBe(1)
    expect(screen.queryByText('AI 暫時無法回覆。')).not.toBeInTheDocument()
    expect(screen.getAllByText('新的想法')).toHaveLength(1)
  })

  it('ai_usage_exceeded says the AI usage limit was reached', async () => {
    mockDetail(makeDetail())
    server.use(http.post('/api/conversations/c1/messages', () => postSse(errorFrame('ai_usage_exceeded'))))
    renderPage()
    await send('新的想法')
    expect(await screen.findByText('AI 用量已達上限，請稍後再試。')).toBeInTheDocument()
  })

  it('shows the network error text when the connection drops mid-stream', async () => {
    mockDetail(makeDetail())
    server.use(
      http.post(
        '/api/conversations/c1/messages',
        () =>
          new HttpResponse(
            new ReadableStream<Uint8Array>({
              start(c) {
                c.enqueue(enc.encode(messageFrame()))
                c.error(new Error('connection dropped'))
              },
            }),
            { headers: { 'Content-Type': 'text/event-stream' } },
          ),
      ),
    )
    renderPage()
    await send('新的想法')
    expect(await screen.findByText('無法連線到伺服器，請檢查網路後再試。')).toBeInTheDocument()
  })

  it('offers a stream-only retry when the loaded history ends with an unanswered student message', async () => {
    mockDetail(makeDetail({}, [makeMessage({ id: 'm1', content: '還沒被回覆的想法' })]))
    let streams = 0
    server.use(
      http.post('/api/conversations/c1/stream', () => {
        streams += 1
        return sse(delta('補上的回覆'), doneFrame())
      }),
    )
    renderPage()
    expect(await screen.findByText('蘇格拉底還沒有回覆你的最後一則訊息。')).toBeInTheDocument()
    await userEvent.click(screen.getByRole('button', { name: '重試' }))
    expect(await screen.findByText('補上的回覆')).toBeInTheDocument()
    expect(streams).toBe(1)
    await waitFor(() => expect(screen.queryByText('蘇格拉底還沒有回覆你的最後一則訊息。')).not.toBeInTheDocument())
  })
})

describe('ConversationPage: F-41.15 reply presentation', () => {
  const first = '你怎麼判斷'
  const rest = '這個理由足夠？'
  const full = first + rest

  async function startReply() {
    mockDetail(makeDetail({ turn_count: 0 }, []))
    let controller!: ReadableStreamDefaultController<Uint8Array>
    let closed = false
    const close = () => {
      if (closed) return
      closed = true
      controller.close()
    }
    const body = new ReadableStream<Uint8Array>({
      start(stream) {
        controller = stream
        stream.enqueue(enc.encode(messageFrame()))
      },
      cancel() {
        closed = true
      },
    })
    onTestFinished(close)
    server.use(
      http.post('/api/conversations/c1/messages', () =>
        new HttpResponse(body, { headers: { 'Content-Type': 'text/event-stream' } }),
      ),
    )
    renderPage()
    await send('我想先比較兩個理由')
    const log = screen.getByRole('log')
    return {
      log,
      reply: () => log.querySelector('[data-role="ai"]'),
      emit: async (frame: string, { final = false } = {}) => {
        await act(async () => {
          controller.enqueue(enc.encode(frame))
          if (final) close()
        })
      },
    }
  }

  it('shows the thinking prompt in the AI message before the first delta', async () => {
    const { reply } = await startReply()
    await waitFor(() => expect(reply()).toHaveTextContent('正在想下一個問題'))
  })

  it('lets the student type the next message while the reply streams, but not send it', async () => {
    const { emit, log, reply } = await startReply()
    const input = screen.getByRole('textbox', { name: '訊息輸入' })
    await waitFor(() => expect(reply()).toHaveTextContent('正在想下一個問題'))
    expect(input).toBeEnabled()
    await userEvent.type(input, '下一個想法')
    await emit(delta(first))
    await waitFor(() => expect(reply()).toHaveTextContent(first))
    // Enter 不送出、不換行；Esc 不會中斷蘇格拉底的回覆
    await userEvent.type(input, '{Enter}{Escape}')
    expect(input).toHaveValue('下一個想法')
    expect(screen.getByRole('button', { name: '送出' })).toBeDisabled()
    await userEvent.type(input, '{Shift>}{Enter}{/Shift}第二行')
    await emit(delta('？為什麼'))
    await emit(doneFrame(), { final: true })
    await waitFor(() => expect(screen.getByRole('button', { name: '送出' })).toBeEnabled())
    expect(reply()).toHaveTextContent('你怎麼判斷？為什麼')
    expect(input).toHaveValue('下一個想法\n第二行')
    expect(log.querySelectorAll('[data-role="student"]')).toHaveLength(1)
  })

  it('updates the same busy AI message from thinking through successive deltas', async () => {
    const { emit, log, reply } = await startReply()
    await waitFor(() => expect(reply()).toBeInTheDocument())
    const message = reply()
    await emit(delta(first))
    await waitFor(() => expect(reply()).toHaveTextContent(first))
    expect(reply()).toBe(message)
    expect(reply()).not.toHaveTextContent(rest)
    await emit(delta(rest))
    await waitFor(() => expect(reply()).toHaveTextContent(full))
    expect(reply()).toBe(message)
    expect(log.querySelectorAll('[data-role="ai"]')).toHaveLength(1)
    expect(message).toHaveAttribute('aria-busy', 'true')
  })

  it('retains text already shown when the stream fails and offers retry', async () => {
    const { emit, reply } = await startReply()
    await emit(delta(first))
    await waitFor(() => expect(reply()).toHaveTextContent(first))
    await emit(errorFrame('ai_unavailable'), { final: true })
    expect(await screen.findByRole('button', { name: '重試' })).toBeInTheDocument()
    expect(reply()).toHaveTextContent(first)
    expect(reply()).toHaveTextContent('回覆中斷')
  })

  it('announces the complete reply once through a status region after streaming', async () => {
    const { emit, reply } = await startReply()
    await emit(delta(first))
    await waitFor(() => expect(reply()).toHaveTextContent(first))
    expect(screen.queryAllByRole('status').filter((status) => status.textContent?.includes(first))).toHaveLength(0)
    await emit(delta(rest))
    await waitFor(() => expect(reply()).toHaveTextContent(full))
    expect(screen.queryAllByRole('status').filter((status) => status.textContent?.includes(full))).toHaveLength(0)
    await emit(doneFrame(), { final: true })
    await waitFor(() => {
      expect(screen.queryAllByRole('status').filter((status) => status.textContent?.includes(full))).toHaveLength(1)
      expect(reply()).not.toHaveAttribute('aria-busy', 'true')
    })
  })
})

describe('ConversationPage: coming back mid-reply', () => {
  const unanswered = [makeMessage({ id: 'm1', content: '還沒被回覆的想法' })]

  it('re-attaches to a reply that is still generating, without asking to retry', async () => {
    mockDetail(makeDetail({ generating: true }, unanswered))
    let streams = 0
    server.use(
      http.post('/api/conversations/c1/stream', () => {
        streams += 1
        return sse(delta('已產生的部分，'), delta('接著的部分'), doneFrame())
      }),
    )
    renderPage()
    expect(await screen.findByText('已產生的部分，接著的部分')).toBeInTheDocument()
    expect(streams).toBe(1)
    expect(screen.queryByText('蘇格拉底還沒有回覆你的最後一則訊息。')).not.toBeInTheDocument()
  })

  it('shows the saved reply when it finished just before re-attaching', async () => {
    let details = 0
    server.use(
      http.get('/api/conversations/c1', () => {
        details += 1
        return HttpResponse.json(
          details === 1
            ? makeDetail({ generating: true }, unanswered)
            : makeDetail({}, [...unanswered, makeMessage({ id: 'm2', role: 'ai', content: '剛存好的回覆' })]),
        )
      }),
      http.post('/api/conversations/c1/stream', () => apiError(409, 'nothing_to_reply')),
    )
    renderPage()
    expect(await screen.findByText('剛存好的回覆')).toBeInTheDocument()
    // 語音提示的 Toast 會預先放一個空的 alert 區塊給螢幕閱讀器；這裡只確認沒有任何錯誤內容
    expect(screen.queryAllByRole('alert').filter((alert) => alert.textContent)).toEqual([])
  })

  it('does not open a stream by itself when no reply is generating', async () => {
    mockDetail(makeDetail({}, unanswered))
    let streams = 0
    server.use(
      http.post('/api/conversations/c1/stream', () => {
        streams += 1
        return sse(doneFrame())
      }),
    )
    renderPage()
    expect(await screen.findByText('蘇格拉底還沒有回覆你的最後一則訊息。')).toBeInTheDocument()
    expect(streams).toBe(0)
  })
})

describe('ConversationPage: suggest end', () => {
  it('shows the wrap-up banner after a done event with suggest_end', async () => {
    mockDetail(makeDetail())
    server.use(
      http.post('/api/conversations/c1/messages', () => postSse(delta('收尾提問'), doneFrame({ suggest_end: true }))),
    )
    renderPage()
    await screen.findByRole('textbox', { name: '訊息輸入' })
    expect(screen.queryByTestId('suggest-end')).not.toBeInTheDocument()
    await send('新的想法')
    const banner = await screen.findByTestId('suggest-end')
    expect(banner).toHaveTextContent('討論得差不多了')
    expect(screen.getByRole('button', { name: '結束討論' })).toBeEnabled()
  })

  it('shows the banner immediately when the loaded conversation suggests ending', async () => {
    mockDetail(makeDetail({ converge_ready: true, suggest_end: true }))
    renderPage()
    expect(await screen.findByTestId('suggest-end')).toBeInTheDocument()
  })

  it('explains in visible text what ending does and that the student may go on', async () => {
    mockDetail(makeDetail({ suggest_end: true }))
    renderPage()
    const banner = await screen.findByTestId('suggest-end')
    expect(banner).toHaveAttribute('role', 'status')
    const body = within(banner).getByText(/AI 會產生總結/)
    expect(body).toHaveTextContent('不能再傳送訊息')
    expect(body).toHaveTextContent('也可以繼續討論')
    expect(body.closest('.sr-only')).toBeNull()
    // 說明只有一份，按鈕指向它
    expect(screen.getAllByText('討論得差不多了')).toHaveLength(1)
    expect(screen.getByRole('button', { name: '結束討論' })).toHaveAccessibleDescription(body.textContent!)
    expect(screen.getByRole('textbox', { name: '訊息輸入' })).toBeEnabled()
  })

  it('dismisses the guidance while keeping the end action prominent and usable', async () => {
    mockDetail(makeDetail({ suggest_end: true }))
    renderPage()
    const dismiss = await screen.findByRole('button', { name: '關閉收尾提示' })
    await userEvent.click(dismiss)
    expect(screen.queryByTestId('suggest-end')).not.toBeInTheDocument()
    const end = screen.getByRole('button', { name: '結束討論' })
    expect(end).toHaveAttribute('data-vedute-variant', 'primary')
    expect(end).not.toHaveAttribute('aria-describedby')
    expect(end).toHaveFocus()
    await userEvent.click(end)
    expect(await screen.findByRole('alertdialog')).toBeVisible()
  })

  it('lets the student end at any time without the guidance', async () => {
    mockDetail(makeDetail({ suggest_end: false }))
    renderPage()
    const end = await screen.findByRole('button', { name: '結束討論' })
    expect(end).toBeEnabled()
    expect(end).not.toHaveAttribute('aria-describedby')
    expect(screen.queryByText('討論得差不多了')).not.toBeInTheDocument()
  })

  // 維度對話已收斂但六維還沒問完：AI 還會繼續發問，不催學生結束（staging 2026-12-08）
  it('does not show the banner when converged but the server does not suggest ending yet', async () => {
    mockDetail(makeDetail({ converge_ready: true, suggest_end: false }))
    renderPage()
    await screen.findByRole('textbox', { name: '訊息輸入' })
    expect(screen.queryByTestId('suggest-end')).not.toBeInTheDocument()
  })
})

describe('ConversationPage: ending', () => {
  const endedAt = '2026-03-07T06:00:00Z'
  const notice = '授課教師可查看完整對話、摘要和已產生的邏輯樹'

  // 另一個分頁先多聊一回合再結束；這個分頁還停在舊內容
  function mockEndedElsewhere({ failures = 0 } = {}) {
    let refused = false
    let left = failures
    server.use(
      http.get('/api/conversations/c1', () => {
        if (!refused) return HttpResponse.json(makeDetail({ turn_count: 1 }, [
          makeMessage({ id: 'm1', content: '共同的想法' }),
          makeMessage({ id: 'm2', role: 'ai', content: '共同的追問' }),
        ]))
        if (left-- > 0) return apiError(500, 'internal')
        return HttpResponse.json(makeDetail({ status: 'ended', turn_count: 2, ended_at: endedAt }, [
          makeMessage({ id: 'm1', content: '共同的想法' }),
          makeMessage({ id: 'm2', role: 'ai', content: '共同的追問' }),
          makeMessage({ id: 'm3', content: '另一個分頁的最後想法' }),
          makeMessage({ id: 'm4', role: 'ai', content: '另一個分頁的結束語', question_type: 'wrap_up' }),
        ]))
      }),
      http.post('/api/conversations/c1/messages', () => {
        refused = true
        return apiError(409, 'conversation_ended')
      }),
    )
    mockSummaries(makeSummary())
  }

  it('replaces a refused message with the saved conversation when it ended elsewhere', async () => {
    mockEndedElsewhere()
    const { container } = renderPage()
    await send('沒有送成功的想法')
    const log = within(await screen.findByRole('log'))
    expect(await log.findByText('另一個分頁的最後想法')).toBeInTheDocument()
    expect(log.getByText('另一個分頁的結束語')).toBeInTheDocument()
    expect(log.queryByText('沒有送成功的想法')).not.toBeInTheDocument()
    expect(log.queryByText(/尚未回答/)).not.toBeInTheDocument()
    expect(screen.getAllByRole('alert').map((el) => el.textContent)).toContain('對話已在其他地方結束，這則訊息沒有送出。')
    // 頁首與摘要卡用同一份最終資料
    await waitFor(() => expect(screen.getAllByText('回合：2')).toHaveLength(2))
    expect(container.querySelector('[data-vedute-stage-scale]')).toBeNull()
  })

  it('drops the refused message even when the final refresh fails, then corrects the rest on retry', async () => {
    mockEndedElsewhere({ failures: 1 })
    renderPage()
    await send('沒有送成功的想法')
    const log = within(await screen.findByRole('log'))
    const panel = within(await screen.findByRole('region', { name: 'AI 學習總結' }))
    const retry = await panel.findByRole('button', { name: '重試' })
    expect(log.getByText('共同的追問')).toBeInTheDocument()
    expect(log.queryByText('沒有送成功的想法')).not.toBeInTheDocument()
    expect(screen.getByText('回合：1')).toBeInTheDocument()
    await userEvent.click(retry)
    expect(await log.findByText('另一個分頁的最後想法')).toBeInTheDocument()
  })

  it('corrects the conversation after a failed refresh when the interface language changes', async () => {
    mockEndedElsewhere({ failures: 1 })
    renderPage()
    await send('沒有送成功的想法')
    const log = within(await screen.findByRole('log'))
    await screen.findByText('無法更新對話結束資訊，請重試。')
    await userEvent.click(screen.getByRole('button', { name: 'switch-en' }))
    expect(await log.findByText('另一個分頁的最後想法')).toBeInTheDocument()
    expect(log.queryByText('沒有送成功的想法')).not.toBeInTheDocument()
  })

  it('does not rebuild the conversation when it already matches the saved one', async () => {
    let done = false
    server.use(
      http.get('/api/conversations/c1', () => HttpResponse.json(done
        ? makeDetail({ status: 'ended', turn_count: 1, ended_at: endedAt }, [
            makeMessage({ id: 'srv-1', content: '新的想法' }),
            makeMessage({ id: 'ai-new', role: 'ai', content: '謝謝你的思考。', question_type: 'wrap_up' }),
          ])
        : makeDetail({ turn_count: 0 }, []))),
      http.post('/api/conversations/c1/messages', () => {
        done = true
        return postSse(delta('謝謝你的思考。'), doneFrame({ ended: true, question_type: 'wrap_up' }))
      }),
    )
    mockSummaries(makeSummary())
    renderPage()
    await send('新的想法')
    const log = await screen.findByRole('log')
    const reply = (await within(log).findByText('謝謝你的思考。')).closest('[data-role="ai"]')
    const panel = within(await screen.findByRole('region', { name: 'AI 學習總結' }))
    await panel.findByText(/\d.*結束$/)
    expect(log.querySelector('[data-role="ai"]')).toBe(reply)
    expect(screen.queryByText('對話已在其他地方結束，這則訊息沒有送出。')).not.toBeInTheDocument()
  })

  it('retries only the final detail after a failed refresh and keeps the received summary', async () => {
    let ended = false
    let refreshes = 0
    server.use(
      http.get('/api/conversations/c1', () => {
        if (!ended) return HttpResponse.json(makeDetail({ turn_count: 3 }))
        if (++refreshes === 1) return apiError(500, 'internal')
        return HttpResponse.json(makeDetail({ status: 'ended', turn_count: 4, ended_at: endedAt }))
      }),
      http.post('/api/conversations/c1/messages', () => {
        ended = true
        return sse(messageFrame(true))
      }),
    )
    const summaries = mockSummaries(makeSummary())
    renderPage()
    await send('最後一個想法')
    const panel = within(await screen.findByRole('region', { name: 'AI 學習總結' }))
    await panel.findByText('合成立場：支持扳動拉桿')
    const alert = await panel.findByRole('alert')
    expect(alert).toHaveTextContent('無法更新對話結束資訊')
    expect(panel.queryByText('回合：3')).toBeNull()
    expect(panel.queryByText(/\d.*結束/)).toBeNull()
    await userEvent.click(within(alert).getByRole('button', { name: '重試' }))
    expect(await panel.findByText('回合：4')).toBeVisible()
    expect(panel.getByText(`${formatDate(endedAt, 'zh-TW')} 結束`)).toBeVisible()
    expect(panel.queryByRole('alert')).toBeNull()
    expect(panel.getByText('合成立場：支持扳動拉桿')).toBeVisible()
    expect(refreshes).toBe(2)
    expect(summaries.count).toBe(1)
  })

  it('shows no stage indicator in the reopened summary', async () => {
    mockDetail(makeDetail({ status: 'ended' }))
    mockSummaries(makeSummary())
    renderPage()
    const summary = await screen.findByRole('region', { name: 'AI 學習總結' })
    expect(within(summary).queryByRole('list', { name: '追問階段' })).not.toBeInTheDocument()
    expect(within(summary).queryByText(/^(釐清|論證|挑戰)$/)).not.toBeInTheDocument()
  })

  it('shows the reopened activity header with the end date independent of summary completion', async () => {
    const detail = makeDetail({
      status: 'ended', classroom_name: '合成甲班', activity_id: 'a1', activity_title: '課堂討論',
      ended_at: endedAt, turn_count: 7,
    })
    mockDetail(detail)
    mockSummaries(makeSummary({ completed_at: '2026-03-08T06:00:00Z' }))
    renderPage()
    const summary = within(await screen.findByRole('region', { name: 'AI 學習總結' }))
    await summary.findByText('合成立場：支持扳動拉桿')
    expect(summary.getByText('對話已結束')).toBeVisible()
    expect(summary.getByText(detail.title)).toBeVisible()
    expect(summary.getByText('合成甲班')).toBeVisible()
    expect(summary.getByText('回合：7')).toBeVisible()
    expect(summary.getByText(notice)).toBeVisible()
    expect(summary.getByText(`${formatDate(endedAt, 'zh-TW')} 結束`)).toHaveAttribute('datetime', endedAt)
  })

  it('omits teacher notice and missing end date for personal practice in a classroom', async () => {
    mockDetail(makeDetail({ status: 'ended', classroom_name: '合成甲班', ended_at: null }))
    mockSummaries(makeSummary())
    renderPage()
    const summary = within(await screen.findByRole('region', { name: 'AI 學習總結' }))
    await summary.findByText('合成立場：支持扳動拉桿')
    expect(summary.getByText('對話已結束')).toBeVisible()
    expect(summary.queryByText(notice)).toBeNull()
    expect(summary.queryByText(/\d.*結束/)).toBeNull()
  })

  it.each(['manual', 'automatic'])('refreshes final metadata after %s ending without reopening', async (mode) => {
    let ended = false
    server.use(
      http.get('/api/conversations/c1', () => HttpResponse.json(makeDetail(ended
        ? { status: 'ended', ended_at: endedAt, turn_count: 4 }
        : { turn_count: 3 }))),
      http.post('/api/conversations/c1/messages', () => {
        ended = true
        return sse(messageFrame(true))
      }),
      http.post('/api/conversations/c1/end', () => {
        ended = true
        return HttpResponse.json(makeSummary())
      }),
    )
    mockSummaries(makeSummary())
    renderPage()
    if (mode === 'automatic') {
      await send('最後一個想法')
    } else {
      await userEvent.click(await screen.findByRole('button', { name: '結束討論' }))
      await userEvent.click(await screen.findByRole('button', { name: '結束並產生總結' }))
      await userEvent.click(await screen.findByRole('button', { name: '回顧對話' }))
    }
    const summary = within(await screen.findByRole('region', { name: 'AI 學習總結' }))
    expect(await summary.findByText('回合：4')).toBeVisible()
    expect(summary.getByText(`${formatDate(endedAt, 'zh-TW')} 結束`)).toHaveAttribute('datetime', endedAt)
  })

  it('auto_ended: goes straight to the summary without opening a stream', async () => {
    mockDetail(makeDetail())
    server.use(http.post('/api/conversations/c1/messages', () => sse(messageFrame(true))))
    mockSummaries(makeSummary({ status: 'pending', stance: null, reasons: null, completed_at: null }), makeSummary())
    renderPage()
    await send('最後一個想法')
    expect(await screen.findByText('合成立場：支持扳動拉桿')).toBeInTheDocument()
    expect(screen.getByText('已結束')).toBeInTheDocument()
    expect(screen.queryByRole('textbox', { name: '訊息輸入' })).not.toBeInTheDocument()
    expect(screen.getByText('最後一個想法')).toBeInTheDocument()
    await userEvent.click(screen.getByRole('button', { name: '回顧完整對話' }))
    expect(screen.getByRole('heading', { name: /合成題目：電車難題/ })).toHaveFocus()
    await userEvent.click(screen.getByRole('button', { name: '查看摘要' }))
    expect(screen.getByRole('region', { name: '查看摘要' })).toHaveFocus()
  })

  it('asks for confirmation, ends, polls while pending, then shows the ready summary', async () => {
    mockDetail(makeDetail())
    let ends = 0
    server.use(
      http.post('/api/conversations/c1/end', () => {
        ends += 1
        return HttpResponse.json(makeSummary({ status: 'pending', stance: null, reasons: null, completed_at: null }), { status: 202 })
      }),
    )
    const pending = makeSummary({ status: 'pending', stance: null, reasons: null, completed_at: null })
    let summaryCalls = 0
    let releaseSummary: () => void = () => undefined
    const summaryGate = new Promise<void>((resolve) => { releaseSummary = resolve })
    server.use(
      http.get('/api/conversations/c1/summary', async () => {
        summaryCalls += 1
        if (summaryCalls <= 2) return HttpResponse.json(pending)
        await summaryGate
        return HttpResponse.json(makeSummary())
      }),
    )
    renderPage()
    await userEvent.click(await screen.findByRole('button', { name: '結束討論' }))
    expect(await screen.findByRole('alertdialog')).toBeInTheDocument()
    expect(ends).toBe(0)
    await userEvent.keyboard('{Escape}')
    expect(screen.queryByRole('alertdialog')).not.toBeInTheDocument()
    await waitFor(() => expect(screen.getByRole('button', { name: '結束討論' })).toHaveFocus())
    await userEvent.click(screen.getByRole('button', { name: '結束討論' }))
    const reopened = await screen.findByRole('alertdialog')
    await userEvent.click(within(reopened).getByRole('button', { name: '結束並產生總結' }))

    const completion = await screen.findByRole('dialog', { name: /已完成討論/ })
    await userEvent.click(within(completion).getByRole('button', { name: '回顧對話' }))
    expect(screen.queryByRole('dialog')).not.toBeInTheDocument()
    expect(await screen.findByRole('heading', { name: '對話紀錄' })).toBeInTheDocument()

    expect(await screen.findByText('正在產生總結…')).toBeInTheDocument()
    releaseSummary()
    expect(await screen.findByText('合成立場：支持扳動拉桿')).toBeInTheDocument()
    expect(screen.getByText('合成理由：結果論')).toBeInTheDocument()
    expect(screen.getByText('立場')).toBeInTheDocument()
    expect(screen.getByText('核心理由')).toBeInTheDocument()
    expect(screen.queryByText('思考轉折')).not.toBeInTheDocument()
    expect(ends).toBe(1)
    expect(summaryCalls).toBe(3)
    // 結束後唯讀，沒有編輯控制
    expect(screen.queryByRole('textbox')).not.toBeInTheDocument()
    expect(screen.queryByRole('button', { name: '結束討論' })).not.toBeInTheDocument()
    expect(screen.getByText('這場對話已結束，只能閱讀。')).toBeInTheDocument()
  })

  it('shows the translated error and stays active when ending is refused (empty conversation)', async () => {
    mockDetail(makeDetail({}, []))
    server.use(http.post('/api/conversations/c1/end', () => apiError(409, 'empty_conversation')))
    renderPage()
    await userEvent.click(await screen.findByRole('button', { name: '結束討論' }))
    const dialog = await screen.findByRole('alertdialog')
    await userEvent.click(within(dialog).getByRole('button', { name: '結束並產生總結' }))
    expect(await within(dialog).findByText('還沒有討論內容，無法結束。')).toBeInTheDocument()
    expect(screen.queryByRole('dialog', { name: /已完成討論/ })).not.toBeInTheDocument()
    await userEvent.click(within(dialog).getByRole('button', { name: '繼續討論' }))
    await waitFor(() => expect(screen.queryByRole('alertdialog')).not.toBeInTheDocument())
    expect(screen.getByRole('textbox', { name: '訊息輸入' })).toBeInTheDocument()
  })

  it('shows reply_in_progress when the backend refuses to end during a reply', async () => {
    mockDetail(makeDetail())
    server.use(http.post('/api/conversations/c1/end', () => apiError(409, 'reply_in_progress')))
    renderPage()
    await userEvent.click(await screen.findByRole('button', { name: '結束討論' }))
    const dialog = await screen.findByRole('alertdialog')
    await userEvent.click(within(dialog).getByRole('button', { name: '結束並產生總結' }))
    expect(await within(dialog).findByText('蘇格拉底正在回覆，請稍候。')).toBeInTheDocument()
  })

  it('does not double submit while ending is pending', async () => {
    mockDetail(makeDetail())
    let ends = 0
    let release: () => void = () => undefined
    const gate = new Promise<void>((r) => (release = r))
    server.use(
      http.post('/api/conversations/c1/end', async () => {
        ends += 1
        await gate
        return HttpResponse.json(makeSummary({ status: 'pending', stance: null, reasons: null, completed_at: null }), { status: 202 })
      }),
    )
    mockSummaries(makeSummary())
    renderPage()
    await userEvent.click(await screen.findByRole('button', { name: '結束討論' }))
    const dialog = await screen.findByRole('alertdialog')
    const confirm = within(dialog).getByRole('button', { name: '結束並產生總結' })
    await userEvent.click(confirm)
    await waitFor(() => expect(confirm).toBeDisabled())
    // 對話框開啟時背景是 aria-hidden
    expect(screen.getByRole('textbox', { name: '訊息輸入', hidden: true })).toBeDisabled()
    await userEvent.click(confirm)
    release()
    const completion = await screen.findByRole('dialog', { name: /已完成討論/ })
    await userEvent.click(within(completion).getByRole('button', { name: '回顧對話' }))
    await screen.findByText('合成立場：支持扳動拉桿')
    expect(ends).toBe(1)
  })

  it('shows the summary of an already ended conversation read-only', async () => {
    mockDetail(makeDetail({ status: 'ended', ended_at: '2026-03-05T09:00:00Z' }))
    mockSummaries(makeSummary())
    renderPage()
    expect(await screen.findByText('合成立場：支持扳動拉桿')).toBeInTheDocument()
    expect(screen.getByText('已結束')).toBeInTheDocument()
    expect(screen.getByText('我認為應該扳動拉桿。')).toBeInTheDocument()
    expect(screen.queryByRole('textbox')).not.toBeInTheDocument()
    expect(screen.queryByRole('button', { name: '送出' })).not.toBeInTheDocument()
    expect(screen.queryByRole('button', { name: '結束討論' })).not.toBeInTheDocument()
    expect(screen.queryByRole('dialog', { name: /已完成討論/ })).not.toBeInTheDocument()
    expect(screen.getByText('這份總結由 AI 產生，不是成績或正誤評判。')).toBeInTheDocument()
  })

  it('loads one summary and one set of results in reading order, leaving the tree lazy', async () => {
    mockDetail(makeDetail({ status: 'ended' }))
    const summaries = mockSummaries(makeSummary())
    const requests = { radar: 0, books: 0, tree: 0 }
    server.use(
      http.get('/api/conversations/c1/radar', () => {
        requests.radar++
        return HttpResponse.json(makeRadar())
      }),
      http.get('/api/conversations/c1/recommendations', () => {
        requests.books++
        return HttpResponse.json(recommendationReady)
      }),
      http.get('/api/conversations/c1/argument-tree', () => {
        requests.tree++
        return apiError(500, 'internal')
      }),
    )
    renderPage()
    const results = await screen.findByRole('region', { name: '查看摘要' })
    const summary = within(results).getByRole('region', { name: 'AI 學習總結' })
    const radar = await within(results).findByRole('region', { name: '單場雷達圖' })
    const books = within(results).getByRole('region', { name: '推薦書單' })
    await within(books).findByText(recommendationReady.recommendations[0]!.question)
    expect(summary).toAppearBefore(radar)
    expect(radar).toAppearBefore(books)
    expect(summaries.count).toBe(1)
    expect(requests).toEqual({ radar: 1, books: 1, tree: 0 })
    expect(within(results).getByRole('link', { name: '查看邏輯樹' })).toHaveAttribute('href', '/conversations/c1/argument-tree')
  })

  it('lands on the learning summary when the student comes back from the argument tree', async () => {
    mockDetail(makeDetail({ status: 'ended' }))
    mockSummaries(makeSummary())
    renderPage({ route: '/conversations/c1#summary' })
    await waitFor(() => expect(screen.getByRole('region', { name: '查看摘要' })).toHaveFocus())
  })

  it('does not offer the argument tree during an active conversation', async () => {
    mockDetail(makeDetail())
    renderPage()
    await screen.findByRole('textbox', { name: '訊息輸入' })
    expect(screen.queryByRole('link', { name: '查看邏輯樹' })).not.toBeInTheDocument()
  })

  it.each([
    ['zh-TW', '回顧完整對話', '回到我的對話', '查看單場雷達詳情'],
    ['en', 'Review full conversation', 'Back to my conversations', 'View radar details'],
    ['es', 'Revisar la conversación completa', 'Volver a mis conversaciones', 'Ver detalles del radar'],
  ] as const)('offers translated review and return actions without a dead radar button in %s', async (lang, review, back, radar) => {
    mockDetail(makeDetail({ status: 'ended', activity_id: null }))
    mockSummaries(makeSummary())
    renderPage({ lang })
    expect(await screen.findByRole('link', { name: back })).toHaveAttribute('href', '/conversations')
    expect(screen.getByRole('button', { name: review })).toBeEnabled()
    expect(screen.queryByRole('button', { name: radar })).toBeNull()
  })

  it('puts "back to my conversations" last in the ended summary, after every other block', async () => {
    mockDetail(makeDetail({ status: 'ended', ended_at: '2026-03-05T09:00:00Z' }))
    mockSummaries(makeSummary())
    renderPage()
    const back = await screen.findByRole('link', { name: '回到我的對話' })
    expect(back).toHaveAttribute('href', '/conversations')
    const section = back.closest('section') as HTMLElement
    const links = within(section).getAllByRole('link')
    expect(links.at(-1)).toBe(back)
  })

  it('hides "back to my conversations" until the summary is ready', async () => {
    mockDetail(makeDetail({ status: 'ended' }))
    mockSummaries(makeSummary({ status: 'failed', stance: null, reasons: null, completed_at: null }))
    renderPage()
    expect(await screen.findByText('總結產生失敗。')).toBeInTheDocument()
    expect(screen.queryByRole('link', { name: '回到我的對話' })).not.toBeInTheDocument()
  })
})

describe('ConversationPage: summary states', () => {
  const failed = makeSummary({ status: 'failed', stance: null, reasons: null, completed_at: null })

  it('keeps the original visible while the saved translation is pending', async () => {
    mockDetail(makeDetail({ status: 'ended' }))
    server.use(http.get('/api/conversations/c1/summary', () => HttpResponse.json({
      ...makeSummary(), translation: null, translation_pending: true,
    })))
    renderPage({ lang: 'en' })

    expect(await screen.findByText('合成立場：支持扳動拉桿')).toBeInTheDocument()
    expect(screen.getByText('Translation pending. Showing the original summary.')).toBeInTheDocument()
  })

  it('updates the open summary when its pending translation finishes', async () => {
    const translation = { language: 'en' as const, stance: 'Pull the lever', reasons: 'Save more people' }
    mockDetail(makeDetail({ status: 'ended' }))
    mockSummaries(
      { ...makeSummary(), translation: null, translation_pending: true },
      { ...makeSummary(), translation, translation_pending: false },
    )
    renderPage({ lang: 'en' })

    expect(await screen.findByText('合成立場：支持扳動拉桿')).toBeInTheDocument()
    expect(await screen.findByText(translation.stance)).toBeInTheDocument()
    expect(screen.getByText(translation.reasons)).toBeInTheDocument()
    expect(screen.queryByText('Translation pending. Showing the original summary.')).not.toBeInTheDocument()
  })

  it('switches summary labels without translating original questions or changing the stamp', async () => {
    mockDetail(makeDetail({ status: 'ended', conversation_number: 49 }))
    mockSummaries(makeSummary({
      starting_point: '先考慮人數',
      key_question: '你說的「應該」是依據什麼原則呢？',
      claim: '減少傷害',
      take_away_question: '責任會改變嗎？',
    }))
    renderPage()
    await screen.findByRole('heading', { name: '帶走一個問題' })
    await userEvent.click(screen.getByRole('button', { name: 'switch-en' }))
    const journey = await screen.findByRole('list', { name: 'Your thinking journey' })
    expect(within(journey).getByText('你說的「應該」是依據什麼原則呢？')).toBeVisible()
    expect(screen.getByText('責任會改變嗎？')).toBeVisible()
    expect(screen.getByRole('img', { name: 'ΠΙΝ. 49' })).toHaveTextContent('49')
  })

  it('shows the saved stance and reasons in the student account language', async () => {
    const translation = { language: 'en', stance: 'Pull the lever', reasons: 'Save more people' }
    mockDetail(makeDetail({ status: 'ended' }))
    server.use(http.get('/api/conversations/c1/summary', () => HttpResponse.json({
      ...makeSummary(), translation, translation_pending: false,
    })))
    renderPage({ lang: 'en' })

    expect(await screen.findByText(translation.stance)).toBeInTheDocument()
    expect(screen.getByText(translation.reasons)).toBeInTheDocument()
    expect(screen.queryByText('合成立場：支持扳動拉桿')).not.toBeInTheDocument()
  })

  it('failed summary offers retry, which POSTs summary/retry and polls again', async () => {
    mockDetail(makeDetail({ status: 'ended' }))
    mockSummaries(failed, makeSummary())
    let retries = 0
    server.use(
      http.post('/api/conversations/c1/summary/retry', () => {
        retries += 1
        return HttpResponse.json(makeSummary({ status: 'pending', stance: null, reasons: null, completed_at: null }), { status: 202 })
      }),
    )
    renderPage()
    expect(await screen.findByText('總結產生失敗。')).toBeInTheDocument()
    await userEvent.click(screen.getByRole('button', { name: '重新產生總結' }))
    expect(await screen.findByText('合成立場：支持扳動拉桿')).toBeInTheDocument()
    expect(retries).toBe(1)
  })

  it('translates summary_not_retryable', async () => {
    mockDetail(makeDetail({ status: 'ended' }))
    mockSummaries(failed)
    server.use(http.post('/api/conversations/c1/summary/retry', () => apiError(409, 'summary_not_retryable')))
    renderPage()
    await userEvent.click(await screen.findByRole('button', { name: '重新產生總結' }))
    expect(await screen.findByText('目前無法重新產生總結。')).toBeInTheDocument()
    expect(screen.getByRole('button', { name: '重新產生總結' })).toBeEnabled()
  })

  it('stops polling after the time cap and offers to check again', async () => {
    mockDetail(makeDetail({ status: 'ended' }))
    const pending = makeSummary({ status: 'pending', stance: null, reasons: null, completed_at: null })
    const calls = mockSummaries(pending)
    renderPage()
    expect(await screen.findByText('總結花的時間比預期久。')).toBeInTheDocument()
    const stopped = calls.count
    vi.useFakeTimers({ shouldAdvanceTime: true })
    await act(() => vi.advanceTimersByTimeAsync(2000))
    vi.useRealTimers()
    expect(calls.count).toBe(stopped)
    server.use(http.get('/api/conversations/c1/summary', () => HttpResponse.json(makeSummary())))
    await userEvent.click(screen.getByRole('button', { name: '再檢查一次' }))
    expect(await screen.findByText('合成立場：支持扳動拉桿')).toBeInTheDocument()
  })

  it('shows a translated error with retry when the summary request fails', async () => {
    mockDetail(makeDetail({ status: 'ended' }))
    server.use(http.get('/api/conversations/c1/summary', () => apiError(500, 'internal')))
    renderPage()
    expect(await screen.findByText('系統發生錯誤，請稍後再試。')).toBeInTheDocument()
    server.use(http.get('/api/conversations/c1/summary', () => HttpResponse.json(makeSummary())))
    await userEvent.click(screen.getByRole('button', { name: '重試' }))
    expect(await screen.findByText('合成立場：支持扳動拉桿')).toBeInTheDocument()
  })

  it('stops polling when leaving the page', async () => {
    mockDetail(makeDetail({ status: 'ended' }))
    const pending = makeSummary({ status: 'pending', stance: null, reasons: null, completed_at: null })
    const calls = mockSummaries(pending)
    const { unmount } = renderPage()
    await screen.findByText('正在產生總結…')
    await waitFor(() => expect(calls.count).toBeGreaterThan(1))
    unmount()
    const atUnmount = calls.count
    vi.useFakeTimers({ shouldAdvanceTime: true })
    await vi.advanceTimersByTimeAsync(2000)
    vi.useRealTimers()
    expect(calls.count).toBe(atUnmount)
  })

  it('shows the error when summary retry succeeds but the next poll fails', async () => {
    mockDetail(makeDetail({ status: 'ended' }))
    let gets = 0
    server.use(
      http.get('/api/conversations/c1/summary', () => {
        gets += 1
        return gets === 1 ? HttpResponse.json(failed) : apiError(500, 'internal')
      }),
      http.post('/api/conversations/c1/summary/retry', () => HttpResponse.json(makeSummary({ status: 'pending', stance: null, reasons: null, completed_at: null }), { status: 202 })),
    )
    renderPage()
    await userEvent.click(await screen.findByRole('button', { name: '重新產生總結' }))
    expect(await screen.findByText('系統發生錯誤，請稍後再試。')).toBeInTheDocument()
    expect(screen.getByRole('button', { name: '重試' })).toBeInTheDocument()
  })

  it('keeps the summary readable when the radar calculation failed, and offers a retry', async () => {
    mockDetail(makeDetail({ status: 'ended' }))
    mockSummaries(makeSummary())
    server.use(http.get('/api/conversations/c1/radar', () => HttpResponse.json(makeRadarState('failed', true))))
    renderPage()

    expect(await screen.findByText('雷達圖計算失敗，總結不受影響。')).toBeInTheDocument()
    expect(screen.getByRole('button', { name: '重新計算雷達圖' })).toBeInTheDocument()
    expect(screen.getByText('合成立場：支持扳動拉桿')).toBeInTheDocument()
    expect(screen.getByText('合成理由：結果論')).toBeInTheDocument()
  })

  it('does not ask for the radar before the summary is ready', async () => {
    mockDetail(makeDetail({ status: 'ended' }))
    mockSummaries(failed)
    let reads = 0
    server.use(http.get('/api/conversations/c1/radar', () => {
      reads += 1
      return HttpResponse.json(makeRadarState('summary_not_ready'))
    }))
    renderPage()

    expect(await screen.findByText('總結產生失敗。')).toBeInTheDocument()
    expect(reads).toBe(0)
    expect(screen.queryByRole('region', { name: '單場雷達圖' })).not.toBeInTheDocument()
  })

  it('exposes the summary as a named region', async () => {
    mockDetail(makeDetail({ status: 'ended' }))
    mockSummaries(makeSummary())
    renderPage()
    expect(await screen.findByRole('region', { name: 'AI 學習總結' })).toBeInTheDocument()
  })
})

describe('privacy', () => {
  it('does not log message text', async () => {
    const spies = (['log', 'info', 'warn', 'error', 'debug'] as const).map((m) => vi.spyOn(console, m))
    mockDetail(makeDetail())
    server.use(
      http.post('/api/conversations/c1/messages', () => postSse(delta('回覆'), doneFrame())),
    )
    renderPage()
    await send('新的想法')
    await screen.findByText('回覆')
    for (const s of spies) {
      const logged = JSON.stringify(s.mock.calls)
      expect(logged).not.toContain('新的想法')
      expect(logged).not.toContain('回覆')
    }
    spies.forEach((s) => s.mockRestore())
  })
})
