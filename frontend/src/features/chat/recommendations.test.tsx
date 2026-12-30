import { act, renderHook, screen, waitFor, within } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { http, HttpResponse } from 'msw'
import { Link, Route, Routes } from 'react-router'
import { useAuth } from '@/auth/auth-context'
import { afterEach, describe, expect, it, vi } from 'vitest'
import { ConversationPage } from '@/features/chat/conversation-page'
import { RecommendationsPanel } from '@/features/chat/recommendations-panel'
import { makeDetail, makeSummary } from '@/features/chat/test-data'
import { apiError, makeMe, mockMe, renderApp } from '@/test/render'
import { recommendationReady } from '@/test/recommendations-data'
import { server } from '@/test/server'
import type { RecommendationView } from '@/lib/types'
import { useI18n } from '@/i18n'
import { useOnDeviceTranslation } from '@/lib/use-on-device-translation'

const empty: RecommendationView = { status: 'no_results', recommendations: [], teacher_reference_list: [], error_code: null, retry_at: null, can_retry: false }

function renderPanel(data: RecommendationView) {
  mockMe(makeMe({ student: true }))
  server.use(http.get('/api/conversations/c1/recommendations', () => HttpResponse.json(data)))
  return renderApp(<RecommendationsPanel conversationId="c1" pollMs={5} maxPollMs={100} />)
}

function AuthStatus() {
  return <p>{useAuth().status}</p>
}

function LanguageSwitch() {
  const { lang, setLang } = useI18n()
  return <button onClick={() => setLang(lang === 'en' ? 'zh-TW' : 'en')}>Switch interface</button>
}

function renderConversation(status: 'active' | 'ended' = 'ended', summaryStatus: 'ready' | 'failed' = 'ready', language = 'zh-TW') {
  mockMe(makeMe({ student: true }))
  server.use(
    http.get('/api/conversations/c1', () => HttpResponse.json(makeDetail({ status, language }))),
    http.get('/api/conversations/c1/summary', () => HttpResponse.json(makeSummary({ status: summaryStatus }))),
  )
  return renderApp(<Routes><Route path="/conversations/:id" element={<ConversationPage pollMs={5} maxPollMs={400} />} /></Routes>, { route: '/conversations/c1' })
}

describe('推薦文字只在 Chrome 裝置端翻譯', () => {
  const book = recommendationReady.recommendations[0]!

  afterEach(() => {
    vi.unstubAllGlobals()
    Reflect.deleteProperty(navigator, 'userAgentData')
    vi.restoreAllMocks()
  })

  function stubTranslator(brand?: string, supported = true) {
    const userAgentData = brand ? { brands: [{ brand: 'Chromium' }, { brand }] } : undefined
    Object.defineProperty(navigator, 'userAgentData', { configurable: true, value: userAgentData })
    const translate = vi.fn(async (text: string) => `EN ${text}`)
    const availability = vi.fn(async () => 'available')
    const create = vi.fn(async () => ({ translate }))
    vi.stubGlobal('Translator', supported ? { availability, create } : undefined)
    return { availability, create, translate }
  }

  async function setup(brand?: string, supported = true) {
    const translator = stubTranslator(brand, supported)
    mockMe(makeMe({ student: true }))
    server.use(http.get('/api/conversations/c1/recommendations', () => HttpResponse.json(recommendationReady)))
    renderApp(<><LanguageSwitch /><RecommendationsPanel conversationId="c1" sourceLanguage="zh-TW" /></>)
    await screen.findByText(book.reason)
    expect(translator.availability).not.toHaveBeenCalled()
    const fetch = vi.spyOn(globalThis, 'fetch')
    const user = userEvent.setup()
    const toggle = () => user.click(screen.getByRole('button', { name: 'Switch interface' }))
    return { ...translator, toggle, fetch }
  }

  it('從已結束的對話取得來源語言，翻譯輸入只有推薦文字，不含訊息、身分或出版資料', async () => {
    const { create, translate } = stubTranslator('Google Chrome')
    const spanish = { ...book, reason: 'Elegir implica responder.', question: '¿Por qué?' }
    server.use(http.get('/api/conversations/c1/recommendations', () => HttpResponse.json({ ...recommendationReady, recommendations: [spanish] })))
    translate.mockResolvedValueOnce('選擇涉及責任。').mockResolvedValueOnce('為什麼？')
    renderConversation('ended', 'ready', 'es')
    expect(await screen.findByText('選擇涉及責任。')).toBeInTheDocument()
    expect(screen.getByText('為什麼？')).toBeInTheDocument()
    expect(create).toHaveBeenCalledWith({ sourceLanguage: 'es-ES', targetLanguage: 'zh-TW' })
    expect(translate.mock.calls).toEqual([[spanish.reason], [spanish.question]])
  })

  it('保留理由與思考題中重複出現的版本書名，共用前綴時先辨識完整書名', async () => {
    const { translate } = stubTranslator('Google Chrome')
    const titles = ['Ética', 'Ética (I) [A]']
    const spanish = {
      ...book,
      editions: titles.map(title => ({ ...book.editions[0]!, title })),
      reason: 'Lee Ética (I) [A] y Ética.',
      question: '¿Qué propone Ética (I) [A]?',
    }
    server.use(http.get('/api/conversations/c1/recommendations', () => HttpResponse.json({ ...recommendationReady, recommendations: [spanish] })))
    translate.mockResolvedValueOnce('讀').mockResolvedValueOnce('與').mockResolvedValueOnce('如何看待')
    renderConversation('ended', 'ready', 'es')
    expect(await screen.findByText('讀 Ética (I) [A] 與 Ética.')).toBeInTheDocument()
    expect(screen.getByText('如何看待 Ética (I) [A]?')).toBeInTheDocument()
    expect(translate.mock.calls).toEqual([['Lee'], ['y'], ['¿Qué propone']])
  })

  it('短書名不拆開拉丁單字或個資佔位詞', async () => {
    const { translate } = stubTranslator('Google Chrome')
    const item = {
      ...book,
      editions: ['It', 'E'].map(title => ({ ...book.editions[0]!, title })),
      reason: 'Italy and It',
      question: 'Ask [EMAIL] why',
    }
    server.use(http.get('/api/conversations/c1/recommendations', () => HttpResponse.json({ ...recommendationReady, recommendations: [item] })))
    renderConversation('ended', 'ready', 'en')
    await waitFor(() => expect(translate.mock.calls).toEqual([['Italy and'], ['Ask'], ['why']]))
    expect(await screen.findByText('EN Italy and It')).toBeInTheDocument()
    expect(screen.getByText('EN Ask [EMAIL] EN why')).toBeInTheDocument()
  })

  it('切換語言只翻理由與思考題，同一頁切回時沿用譯文，書目不變且不發出網路請求', async () => {
    const { toggle, translate, create, fetch } = await setup('Google Chrome')
    await toggle()
    expect(await screen.findByText(`EN ${book.reason}`)).toBeInTheDocument()
    expect(screen.getByText(`EN ${book.question}`)).toBeInTheDocument()
    expect(screen.getByText(book.editions[0]!.title)).toBeInTheDocument()
    expect(screen.getByText(book.editions[0]!.authors)).toBeInTheDocument()
    expect(create).toHaveBeenCalledWith({ sourceLanguage: 'zh-TW', targetLanguage: 'en' })
    await toggle()
    expect(screen.getByText(book.reason)).toBeInTheDocument()
    await toggle()
    expect(await screen.findByText(`EN ${book.question}`)).toBeInTheDocument()
    expect(translate.mock.calls).toEqual([[book.reason], [book.question]])
    expect(fetch).not.toHaveBeenCalled()
  })

  it.each([
    ['Edge', 'Microsoft Edge', true],
    ['沒有 userAgentData', undefined, true],
    ['Chrome 沒有 Translator', 'Google Chrome', false],
  ] as const)('%s 保留原文，不呼叫翻譯與網路', async (_, brand, supported) => {
    const { toggle, availability, translate, fetch } = await setup(brand, supported)
    await toggle()
    expect(screen.getByText(book.reason)).toBeInTheDocument()
    expect(screen.getByText(book.question)).toBeInTheDocument()
    expect(availability).not.toHaveBeenCalled()
    expect(translate).not.toHaveBeenCalled()
    expect(fetch).not.toHaveBeenCalled()
  })

  it('翻譯失敗後，相同內容重新渲染不會重試', async () => {
    const { availability } = stubTranslator('Google Chrome')
    availability.mockResolvedValueOnce('unavailable')
    const { rerender, result } = renderHook(() => useOnDeviceTranslation('zh-TW', 'en', [book.reason, book.question]))
    await act(async () => { rerender() })
    await act(async () => { rerender() })
    expect(availability).toHaveBeenCalledTimes(1)
    expect(result.current).toBeUndefined()
  })

  it('語言包尚未就緒時保留原文，切回該語言才重試', async () => {
    const { toggle, availability, translate, fetch } = await setup('Google Chrome')
    availability.mockResolvedValueOnce('downloadable')
    await toggle()
    expect(screen.getByText(book.reason)).toBeInTheDocument()
    expect(translate).not.toHaveBeenCalled()
    await toggle()
    await toggle()
    expect(await screen.findByText(`EN ${book.reason}`)).toBeInTheDocument()
    expect(availability).toHaveBeenCalledTimes(2)
    expect(fetch).not.toHaveBeenCalled()
  })

  it('翻譯不完整時保留整組原文，不發出網路請求', async () => {
    const { toggle, translate, fetch } = await setup('Google Chrome')
    translate.mockResolvedValueOnce('partial').mockRejectedValueOnce(new Error('unavailable'))
    await toggle()
    expect(translate).toHaveBeenCalledTimes(2)
    expect(screen.getByText(book.reason)).toBeInTheDocument()
    expect(screen.getByText(book.question)).toBeInTheDocument()
    expect(fetch).not.toHaveBeenCalled()
  })
})

describe('學生推薦書單線稿', () => {
  it('在已結束對話的總結下直接顯示保存的書目、來源、理由與思考題', async () => {
    server.use(http.get('/api/conversations/c1/recommendations', () => HttpResponse.json(recommendationReady)))
    renderConversation()
    expect(await screen.findByText('合成立場：支持扳動拉桿')).toBeInTheDocument()
    const panel = await screen.findByRole('region', { name: '推薦書單' })
    expect(within(panel).getByText('合成書目：選擇與責任')).toBeInTheDocument()
    expect(within(panel).getByText('外部資料庫：Google Books')).toBeInTheDocument()
    expect(within(panel).getByText(recommendationReady.recommendations[0]!.reason)).toBeInTheDocument()
    expect(within(panel).getByText(recommendationReady.recommendations[0]!.question)).toBeInTheDocument()
    expect(within(panel).getByRole('link', { name: /查看書目/ })).toHaveAttribute('href', 'https://example.test/books/synthetic')
  })

  it('正常無結果顯示固定文案，不提供重新產生', async () => {
    renderPanel(empty)
    expect(await screen.findByText('目前找不到可靠的資料')).toBeInTheDocument()
    expect(screen.queryByRole('button', { name: /重試|生成/ })).not.toBeInTheDocument()
  })

  it.each([
    ['failed', 'recommendation_ai_failed', '推薦產生失敗，總結不受影響。'],
    ['failed', 'book_source_unavailable', '外部資料庫暫時無法使用'],
    ['interrupted', 'recommendation_interrupted', '推薦未完成'],
  ] as const)('%s / %s 不停留在載入，提供手動重試及完整教師參考書單', async (status, error_code, message) => {
    const references = Array.from({ length: 6 }, (_, index) => ({
      work_id: `00000000-0000-4000-8000-00000000000${index}`,
      source: 'teacher_list' as const,
      editions: [{ ...recommendationReady.recommendations[0]!.editions[0]!, title: `合成參考書 ${index + 1}`, authors: null, publication_year: null, source_url: null }],
    }))
    renderPanel({ ...empty, status, error_code, can_retry: true, teacher_reference_list: references })
    expect(await screen.findByText(message)).toBeInTheDocument()
    expect(screen.getByRole('button', { name: '重試推薦' })).toBeEnabled()
    const list = screen.getByRole('region', { name: '教師參考書單' })
    expect(within(list).getAllByRole('article')).toHaveLength(6)
    expect(within(list).getAllByText('作者未提供')).toHaveLength(6)
    expect(within(list).getAllByText('出版年未提供')).toHaveLength(6)
    expect(within(list).queryByRole('link')).not.toBeInTheDocument()
    expect(within(list).queryByText('推薦理由')).not.toBeInTheDocument()
  })

  it('有推薦但外部服務不可用時仍顯示結果及來源故障訊息', async () => {
    renderPanel({ ...recommendationReady, error_code: 'book_source_unavailable' })
    expect(await screen.findByText('外部資料庫暫時無法使用')).toBeInTheDocument()
    expect(screen.getByText('合成書目：選擇與責任')).toBeInTheDocument()
    expect(screen.queryByRole('button', { name: /重試|生成/ })).not.toBeInTheDocument()
  })

  it('中斷不會自動產生；手動重試時擋住連點，完成後顯示書單', async () => {
    const user = userEvent.setup()
    let result: RecommendationView = { ...empty, status: 'interrupted', can_retry: true }
    let finishPost: () => void = () => {}
    const posted = new Promise<void>((resolve) => { finishPost = resolve })
    const retry = vi.fn(async () => {
      await posted
      result = recommendationReady
      return HttpResponse.json({ ...empty, status: 'pending' }, { status: 202 })
    })
    renderPanel(result)
    server.use(
      http.get('/api/conversations/c1/recommendations', () => HttpResponse.json(result)),
      http.post('/api/conversations/c1/recommendations/retry', retry),
    )
    const button = await screen.findByRole('button', { name: '重試推薦' })
    expect(retry).not.toHaveBeenCalled()
    await user.dblClick(button)
    expect(retry).toHaveBeenCalledTimes(1)
    expect(screen.getByRole('button', { name: '正在重試推薦…' })).toBeDisabled()
    finishPost()
    expect(await screen.findByText('合成書目：選擇與責任')).toBeInTheDocument()
    expect(screen.queryByRole('button', { name: /重試|生成/ })).not.toBeInTheDocument()
  })

  it('依 retry_at 等待冷卻到期，到期仍等學生手動重試', async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true })
    try {
      const retry = vi.fn(() => HttpResponse.json({ ...empty, status: 'pending' }, { status: 202 }))
      renderPanel({ ...empty, status: 'failed', can_retry: true, retry_at: new Date(Date.now() + 60_000).toISOString() })
      server.use(http.post('/api/conversations/c1/recommendations/retry', retry))
      const button = await screen.findByRole('button', { name: '重試推薦' })
      expect(button).toBeDisabled()
      await act(() => vi.advanceTimersByTimeAsync(60_000))
      expect(button).toBeEnabled()
      expect(retry).not.toHaveBeenCalled()
    } finally {
      vi.useRealTimers()
    }
  })

  it('失敗但 API 不允許重試時不顯示重試按鈕', async () => {
    renderPanel({ ...empty, status: 'failed', can_retry: false })
    expect(await screen.findByText('推薦產生失敗，總結不受影響。')).toBeInTheDocument()
    expect(screen.queryByRole('button', { name: /重試|生成/ })).not.toBeInTheDocument()
  })

  it.each([409, 429])('重試遇到 %s 會重新讀取狀態，不自行重送產生請求', async (status) => {
    const user = userEvent.setup()
    let result: RecommendationView = { ...empty, status: 'failed', can_retry: true }
    const retry = vi.fn(() => {
      result = status === 409 ? recommendationReady : { ...result, retry_at: new Date(Date.now() + 60_000).toISOString() }
      return apiError(status, status === 409 ? 'recommendation_not_retryable' : 'recommendation_retry_cooldown')
    })
    renderPanel(result)
    server.use(
      http.get('/api/conversations/c1/recommendations', () => HttpResponse.json(result)),
      http.post('/api/conversations/c1/recommendations/retry', retry),
    )
    await user.click(await screen.findByRole('button', { name: '重試推薦' }))
    if (status === 409) expect(await screen.findByText('合成書目：選擇與責任')).toBeInTheDocument()
    else {
      expect(await screen.findByText('請稍候再重試推薦。')).toBeInTheDocument()
      expect(screen.getByRole('button', { name: '重試推薦' })).toBeDisabled()
    }
    expect(retry).toHaveBeenCalledTimes(1)
  })

  it('讀取被拒絕時顯示安全錯誤與 request ID，重新讀取只發 GET', async () => {
    const user = userEvent.setup()
    const post = vi.fn()
    renderPanel(empty)
    server.use(
      http.get('/api/conversations/c1/recommendations', () => apiError(403, 'forbidden', 'req-recommendations')),
      http.post('/api/conversations/c1/recommendations/retry', post),
    )
    expect(await screen.findByText(/req-recommendations/)).toBeInTheDocument()
    expect(screen.queryByText('合成書目：選擇與責任')).not.toBeInTheDocument()
    server.use(http.get('/api/conversations/c1/recommendations', () => HttpResponse.json(empty)))
    await user.click(screen.getByRole('button', { name: '重新讀取推薦' }))
    expect(await screen.findByText('目前找不到可靠的資料')).toBeInTheDocument()
    expect(post).not.toHaveBeenCalled()
  })

  it('同作品多版本保留各自資料，理由只顯示一次，缺值和不安全連結不猜補', async () => {
    const book = recommendationReady.recommendations[0]!
    renderPanel({
      ...recommendationReady,
      recommendations: [{ ...book, source: 'teacher_list', teacher_recommended: false, editions: [
        { ...book.editions[0]!, title: '合成繁中版本', authors: null, language: null, publication_year: null, source_url: 'javascript:alert(1)' },
        { ...book.editions[0]!, title: 'Synthetic English edition', language: 'en', publication_year: '1999' },
      ] }],
    })
    expect(await screen.findByText('合成繁中版本')).toBeInTheDocument()
    expect(screen.getByText('Synthetic English edition')).toBeInTheDocument()
    expect(screen.getByText('語言未提供')).toBeInTheDocument()
    expect(screen.getByText('英文')).toBeInTheDocument()
    expect(screen.getByText('1999')).toBeInTheDocument()
    expect(screen.getAllByText(book.reason)).toHaveLength(1)
    expect(screen.getByText('教師書單')).toBeInTheDocument()
    expect(screen.queryByText('教師推薦')).not.toBeInTheDocument()
    expect(screen.getAllByRole('link')).toHaveLength(1)
    expect(screen.getByRole('link')).toHaveAttribute('rel', 'noopener noreferrer')
  })

  it.each(['waiting_for_summary', 'pending'] as const)('%s 時只讀取狀態，完成後停止輪詢並顯示推薦', async (status) => {
    let reads = 0
    const retry = vi.fn()
    renderPanel(empty)
    server.use(
      http.get('/api/conversations/c1/recommendations', () => HttpResponse.json(++reads === 1 ? { ...empty, status } : recommendationReady)),
      http.post('/api/conversations/c1/recommendations/retry', retry),
    )
    expect(await screen.findByRole('status')).toHaveTextContent('正在產生推薦書單…')
    expect(await screen.findByText('合成書目：選擇與責任')).toBeInTheDocument()
    expect(reads).toBe(2)
    expect(retry).not.toHaveBeenCalled()
  })

  it('等待過久會停止輪詢；重新讀取可看到完成結果，不重新產生', async () => {
    const user = userEvent.setup()
    renderPanel({ ...empty, status: 'pending' })
    expect(await screen.findByText('推薦仍在處理中，可稍後重新讀取。')).toBeInTheDocument()
    server.use(http.get('/api/conversations/c1/recommendations', () => HttpResponse.json(recommendationReady)))
    await user.click(screen.getByRole('button', { name: '重新讀取推薦' }))
    expect(await screen.findByText('合成書目：選擇與責任')).toBeInTheDocument()
  })

  it('教師兼學生看得到自己的推薦', async () => {
    mockMe(makeMe({ teacher: true, student: true }))
    server.use(http.get('/api/conversations/c1/recommendations', () => HttpResponse.json(recommendationReady)))
    renderApp(<RecommendationsPanel conversationId="c1" />)
    expect(await screen.findByText('合成書目：選擇與責任')).toBeInTheDocument()
  })

  it.each([
    ['未登入', null, 'anon'],
    ['教師', makeMe({ teacher: true }), 'authed'],
    ['管理者兼學生', makeMe({ admin: true, student: true }), 'authed'],
    ['名單外帳號', makeMe(), 'authed'],
  ] as const)('%s 不載入或顯示個人推薦', async (_label, me, status) => {
    const read = vi.fn(() => HttpResponse.json(recommendationReady))
    mockMe(me)
    server.use(http.get('/api/conversations/c1/recommendations', read))
    renderApp(<><AuthStatus /><RecommendationsPanel conversationId="c1" /></>)
    expect(await screen.findByText(status)).toBeInTheDocument()
    expect(read).not.toHaveBeenCalled()
    expect(screen.queryByRole('region')).not.toBeInTheDocument()
  })

  it.each([
    ['zh-TW', '推薦書單', '推薦理由'],
    ['en', 'Recommended reading', 'Why this book'],
    ['es', 'Lecturas recomendadas', 'Por qué este libro'],
  ] as const)('%s 介面未支援裝置端翻譯時保留書目與 AI 結果的原始語言', async (lang, title, reason) => {
    mockMe(makeMe({ student: true }, { language: lang }))
    server.use(http.get('/api/conversations/c1/recommendations', () => HttpResponse.json({ ...recommendationReady, recommendations: [{ ...recommendationReady.recommendations[0]!, teacher_recommended: true }] })))
    renderApp(<RecommendationsPanel conversationId="c1" />, { lang })
    expect(await screen.findByText('合成書目：選擇與責任')).toBeInTheDocument()
    expect(screen.getByRole('region', { name: title })).toBeInTheDocument()
    expect(screen.getByText(reason)).toBeInTheDocument()
    expect(screen.getByText(recommendationReady.recommendations[0]!.reason)).toBeInTheDocument()
  })

  it('切換介面語言不重新讀取或重新產生推薦', async () => {
    const user = userEvent.setup()
    const read = vi.fn(() => HttpResponse.json(recommendationReady))
    const retry = vi.fn()
    mockMe(makeMe({ student: true }))
    server.use(http.get('/api/conversations/c1/recommendations', read), http.post('/api/conversations/c1/recommendations/retry', retry))
    renderApp(<><LanguageSwitch /><RecommendationsPanel conversationId="c1" /></>)
    expect(await screen.findByText('合成書目：選擇與責任')).toBeInTheDocument()
    await user.click(screen.getByRole('button', { name: 'Switch interface' }))
    expect(screen.getByRole('region', { name: 'Recommended reading' })).toBeInTheDocument()
    expect(read).toHaveBeenCalledTimes(1)
    expect(retry).not.toHaveBeenCalled()
  })

  it.each(['active', 'summary_failed'] as const)('%s 不提前載入推薦', async (scenario) => {
    const read = vi.fn(() => HttpResponse.json(recommendationReady))
    server.use(http.get('/api/conversations/c1/recommendations', read))
    renderConversation(scenario === 'active' ? 'active' : 'ended', scenario === 'summary_failed' ? 'failed' : 'ready')
    expect(await screen.findByRole('heading', { name: '合成題目：電車難題' })).toBeInTheDocument()
    if (scenario === 'summary_failed') expect(await screen.findByRole('button', { name: '重新產生總結' })).toBeInTheDocument()
    else expect(await screen.findByRole('button', { name: '結束討論' })).toBeInTheDocument()
    expect(read).not.toHaveBeenCalled()
    expect(screen.queryByRole('region', { name: '推薦書單' })).not.toBeInTheDocument()
  })

  it('切換到無權限的另一場對話時，不顯示前一場書單或重新產生', async () => {
    const user = userEvent.setup()
    const retry = vi.fn()
    mockMe(makeMe({ student: true }))
    server.use(
      http.get('/api/conversations/:id', ({ params }) => HttpResponse.json(makeDetail({ id: String(params.id), status: 'ended' }))),
      http.get('/api/conversations/:id/summary', () => HttpResponse.json(makeSummary())),
      http.get('/api/conversations/c1/recommendations', () => HttpResponse.json(recommendationReady)),
      http.get('/api/conversations/c2/recommendations', () => apiError(403, 'forbidden', 'req-other-conversation')),
      http.post('/api/conversations/:id/recommendations/retry', retry),
    )
    renderApp(<><Link to="/conversations/c2">另一場對話</Link><Routes><Route path="/conversations/:id" element={<ConversationPage pollMs={5} maxPollMs={100} />} /></Routes></>, { route: '/conversations/c1' })
    expect(await screen.findByText('合成書目：選擇與責任')).toBeInTheDocument()
    await user.click(screen.getByRole('link', { name: '另一場對話' }))
    expect(await screen.findByText(/req-other-conversation/)).toBeInTheDocument()
    expect(screen.queryByText('合成書目：選擇與責任')).not.toBeInTheDocument()
    expect(retry).not.toHaveBeenCalled()
  })
})

it('先顯示教師書單，學生按下按鈕才生成，等待期間仍可讀取書單', async () => {
  const user = userEvent.setup()
  mockMe(makeMe({ student: true }))
  const reference = {
    work_id: '00000000-0000-4000-8000-000000000001', source: 'teacher_list' as const,
    editions: [{ ...recommendationReady.recommendations[0]!.editions[0]!, title: '合成參考書' }],
  }
  let result: RecommendationView = { ...empty, status: 'not_started', teacher_reference_list: [reference] }
  const start = vi.fn(() => {
    result = { ...result, status: 'pending' }
    return HttpResponse.json(result, { status: 202 })
  })
  server.use(
    http.get('/api/conversations/c1/recommendations', () => HttpResponse.json(result)),
    http.post('/api/conversations/c1/recommendations', start),
  )
  renderApp(<RecommendationsPanel conversationId="c1" pollMs={30} />)
  const button = await screen.findByRole('button', { name: '生成個人化推薦' })
  expect(screen.getByText('合成參考書')).toBeVisible()
  expect(start).not.toHaveBeenCalled()
  await user.dblClick(button)
  expect(await screen.findByText(/可以先離開/)).toBeVisible()
  expect(screen.getByText('合成參考書')).toBeVisible()
  result = recommendationReady
  expect(await screen.findByText('合成書目：選擇與責任')).toBeVisible()
  expect(screen.queryByRole('button', { name: '生成個人化推薦' })).toBeNull()
  expect(start).toHaveBeenCalledTimes(1)
})

it('沒有教師書單仍能生成，另一分頁已完成時讀取原結果', async () => {
  const user = userEvent.setup()
  mockMe(makeMe({ student: true }))
  let result: RecommendationView = { ...empty, status: 'not_started' }
  const start = vi.fn(() => {
    result = recommendationReady
    return apiError(409, 'recommendation_not_startable')
  })
  server.use(
    http.get('/api/conversations/c1/recommendations', () => HttpResponse.json(result)),
    http.post('/api/conversations/c1/recommendations', start),
  )
  renderApp(<RecommendationsPanel conversationId="c1" />)
  const button = await screen.findByRole('button', { name: '生成個人化推薦' })
  expect(screen.queryByText('教師參考書單')).toBeNull()
  await user.click(button)
  expect(await screen.findByText('合成書目：選擇與責任')).toBeVisible()
  expect(start).toHaveBeenCalledTimes(1)
  expect(screen.queryByRole('button', { name: /重試|生成/ })).toBeNull()
})
