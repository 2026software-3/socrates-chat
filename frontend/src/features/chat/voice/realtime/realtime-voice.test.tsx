import { act, cleanup, screen, waitFor } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { http, HttpResponse } from 'msw'
import { Route, Routes } from 'react-router'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { ConversationPage } from '@/features/chat/conversation-page'
import { makeDetail, makeMessage, makeSummary } from '@/features/chat/test-data'
import { createRealtimeSession, type RealtimeCallbacks } from '@/features/chat/voice/realtime/realtime-session'
import { api } from '@/lib/api'
import { AI_USAGE_STALE_EVENT } from '@/lib/ai-usage-events'
import type { ConversationDetail } from '@/lib/types'
import { useI18n } from '@/i18n'
import { apiError, makeMe, mockMe, renderApp } from '@/test/render'
import { server } from '@/test/server'

// 一次性的語音提示用 Toast：畫面那份之外還有一份給螢幕閱讀器，退場動畫期間也還在 DOM 裡；查提示時只看畫面上那份
const NOTICE_IGNORE = '.sr-only, .vedute-toast[data-exiting] p, script, style'

vi.mock('@/features/chat/voice/realtime/realtime-session', async (original) => ({
  ...(await original<typeof import('@/features/chat/voice/realtime/realtime-session')>()),
  createRealtimeSession: vi.fn(),
}))

const session = { interrupt: vi.fn(), setInterruptible: vi.fn(), close: vi.fn() }
const posts: unknown[] = []

function renderPage(detail: ConversationDetail) {
  server.use(
    http.get('/api/conversations/c1', () => HttpResponse.json(detail)),
    http.post('/api/conversations/c1/messages', async ({ request }) => {
      posts.push(await request.json())
      return apiError(500, 'internal')
    }),
  )
  mockMe(makeMe({ student: true }, { language: 'zh-TW' }))
  return renderApp(
    <Routes>
      <Route path="/conversations/:id" element={<ConversationPage pollMs={5} maxPollMs={400} />} />
    </Routes>,
    { route: '/conversations/c1' },
  )
}

const startButton = () => screen.findByRole('button', { name: '切換到語音對話' })
const callbacks = (): RealtimeCallbacks => vi.mocked(createRealtimeSession).mock.calls.at(-1)![2]

async function startLive() {
  const user = userEvent.setup()
  renderPage(makeDetail({ voice_realtime: true }))
  await user.click(await startButton())
  return { user, cb: callbacks() }
}

// 只延遲這一次補讀；後續回合、手動結束與最終詳情照常走 MSW。
function delayVoiceRefresh(cb: RealtimeCallbacks) {
  let resolve!: (detail: ConversationDetail) => void
  const pending = new Promise<ConversationDetail>((done) => { resolve = done })
  const get = vi.spyOn(api, 'get').mockReturnValueOnce(pending)
  try {
    act(() => cb.onSettled())
    expect(get.mock.calls[0]?.[0]).toBe('/api/conversations/c1')
  } finally {
    get.mockRestore()
  }
  return async () => {
    await act(async () => {
      resolve(makeDetail({ voice_realtime: true, turn_count: 1, status: 'active', suggest_end: false }))
      await pending
    })
  }
}

describe('server voice conversation', () => {
  beforeEach(() => {
    posts.length = 0
    vi.mocked(createRealtimeSession).mockReset()
    vi.mocked(createRealtimeSession).mockReturnValue(session)
  })

  afterEach(() => {
    vi.clearAllMocks()
  })

  it('is not used when the server has it off', async () => {
    const user = userEvent.setup()
    renderPage(makeDetail({ voice_realtime: false }))
    await user.click(await startButton())
    expect(createRealtimeSession).not.toHaveBeenCalled()
  })

  it('is enabled for all supported trilingual languages (zh-TW, en, es) and skipped for others', async () => {
    for (const language of ['en', 'es']) {
      vi.mocked(createRealtimeSession).mockClear()
      const user = userEvent.setup()
      renderPage(makeDetail({ voice_realtime: true, language }))
      await user.click(await startButton())
      expect(createRealtimeSession).toHaveBeenCalledWith('c1', 'zh-TW', expect.anything(), true)
      cleanup()
    }
    vi.mocked(createRealtimeSession).mockClear()
    const user = userEvent.setup()
    renderPage(makeDetail({ voice_realtime: true, language: 'fr' }))
    await user.click(await startButton())
    expect(createRealtimeSession).not.toHaveBeenCalled()
  })

  it('ends the voice session when the interface language changes and restarts in the new language', async () => {
    function SwitchToEnglish() {
      const { setLang } = useI18n()
      return (
        <button type="button" onClick={() => setLang('en')}>
          switch-to-en
        </button>
      )
    }
    server.use(http.get('/api/conversations/c1', () => HttpResponse.json(makeDetail({ voice_realtime: true }))))
    mockMe(makeMe({ student: true }, { language: 'zh-TW' }))
    renderApp(
      <Routes>
        <Route
          path="/conversations/:id"
          element={
            <>
              <SwitchToEnglish />
              <ConversationPage />
            </>
          }
        />
      </Routes>,
      { route: '/conversations/c1' },
    )
    const user = userEvent.setup()
    await user.click(await startButton())
    expect(createRealtimeSession).toHaveBeenLastCalledWith('c1', 'zh-TW', expect.anything(), true)

    await user.click(screen.getByRole('button', { name: 'switch-to-en' }))
    await waitFor(() => expect(session.close).toHaveBeenCalled())

    await user.click(await screen.findByRole('button', { name: 'Switch to voice conversation' }))
    expect(createRealtimeSession).toHaveBeenLastCalledWith('c1', 'en', expect.anything(), true)
  })

  it('tells the student where the voice goes and locks typing while connected', async () => {
    await startLive()
    expect(createRealtimeSession).toHaveBeenCalledWith('c1', 'zh-TW', expect.anything(), true)
    expect(screen.queryByText(/即時傳到本系統的伺服器/, { ignore: NOTICE_IGNORE })).not.toBeInTheDocument()
    // 即時語音的隱私說明併進頁首那顆鎖頭，只在即時語音進行中多顯示一段；不另放「語音隱私說明」鎖頭（#1025）
    expect(screen.queryByRole('button', { name: '語音隱私說明' })).not.toBeInTheDocument()
    await userEvent.click(screen.getByRole('button', { name: '隱私說明' }))
    expect(await screen.findByRole('tooltip')).toHaveTextContent(/即時傳到本系統的伺服器/)
    // 語音模式只佔一列，沒有輸入框
    expect(screen.queryByRole('textbox', { name: '訊息輸入' })).not.toBeInTheDocument()
  })

  it('shows a voice turn in the thread without posting it', async () => {
    const { cb } = await startLive()
    act(() => {
      cb.onPhase('listening')
      cb.onTranscript('合成的語音發言')
    })
    expect(await screen.findByText('合成的語音發言')).toBeInTheDocument()
    act(() => cb.onReplyDelta('那你認為'))
    act(() => cb.onReplyDelta('為什麼？'))
    expect(await screen.findByText('那你認為為什麼？')).toBeInTheDocument()
    act(() => cb.onReplyEnd())
    await waitFor(() => expect(screen.getByText('回合：2')).toBeInTheDocument())
    expect(posts).toEqual([])
  })

  it('puts an interrupted utterance and the reply to the next one in order', async () => {
    const { cb } = await startLive()
    const aiBubbles = screen.getAllByText('蘇格拉底').length
    act(() => {
      cb.onPhase('listening')
      cb.onTranscript('甲')
    })
    expect(await screen.findByText('甲')).toBeInTheDocument()

    act(() => {
      cb.onReplyEnd()
      cb.onTranscript('乙')
    })
    expect(await screen.findByText('乙')).toBeInTheDocument()
    act(() => cb.onReplyDelta('回覆'))
    const reply = await screen.findByText('回覆')
    const first = screen.getByText('甲')
    const second = screen.getByText('乙')
    expect(first.compareDocumentPosition(second) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy()
    expect(second.compareDocumentPosition(reply) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy()
    expect(screen.getAllByText('蘇格拉底')).toHaveLength(aiBubbles + 1)
    act(() => cb.onReplyEnd())
  })

  it('counts an interrupted utterance and its follow-up as one turn in the header', async () => {
    const { cb } = await startLive()
    expect(screen.getByText('回合：1')).toBeInTheDocument()
    act(() => {
      cb.onPhase('listening')
      cb.onTranscript('甲')
    })
    expect(await screen.findByText('回合：2')).toBeInTheDocument()

    act(() => {
      cb.onReplyEnd()
      cb.onTranscript('乙')
    })
    expect(await screen.findByText('乙')).toBeInTheDocument()
    expect(screen.getByText('回合：2')).toBeInTheDocument()
    act(() => cb.onReplyEnd())
  })

  it('takes the turn count from the server after a turn, even when text arrived but was never heard', async () => {
    const user = userEvent.setup()
    renderPage(makeDetail({ voice_realtime: true, turn_count: 1 }))
    await user.click(await startButton())
    const cb = callbacks()
    act(() => {
      cb.onPhase('listening')
      cb.onTranscript('甲')
    })
    act(() => cb.onReplyDelta('回'))
    act(() => {
      cb.onReplyEnd()
      cb.onTranscript('乙')
    })
    expect(await screen.findByText('回合：3')).toBeInTheDocument()

    const saved = makeDetail({ voice_realtime: true, turn_count: 2 }, [
      ...makeDetail().messages,
      makeMessage({ id: 'v1', content: '甲', source: 'speech-cascade' }),
      makeMessage({ id: 'v2', role: 'ai', content: '回' }),
      makeMessage({ id: 'v3', content: '乙', source: 'speech-cascade' }),
    ])
    server.use(http.get('/api/conversations/c1', () => HttpResponse.json(saved)))
    act(() => cb.onSettled())
    expect(await screen.findByText('回合：2')).toBeInTheDocument()
    act(() => cb.onReplyEnd())
  })

  it('does not subtract a new utterance that arrived while the previous voice turn was refreshing', async () => {
    const { cb } = await startLive()
    const finishRefresh = delayVoiceRefresh(cb)
    act(() => {
      cb.onPhase('listening')
      cb.onTranscript('下一輪的發言')
    })
    expect(await screen.findByText('回合：2')).toBeInTheDocument()

    await finishRefresh()
    expect(screen.getByText('回合：2')).toBeInTheDocument()
    act(() => cb.onReplyEnd())
  })

  it('takes the ending from the server after a turn', async () => {
    const { cb } = await startLive()
    server.use(http.get('/api/conversations/c1', () => HttpResponse.json(makeDetail({ status: 'ended', voice_realtime: true }))))
    server.use(http.get('/api/conversations/c1/summary', () => HttpResponse.json({ status: 'generating', translation_pending: false })))
    act(() => cb.onSettled())
    expect(await screen.findByText('這場對話已結束，只能閱讀。')).toBeInTheDocument()
    expect(session.close).toHaveBeenCalled()
  })

  it('keeps the discussion read-only when a voice refresh arrives after manual completion', async () => {
    const { user, cb } = await startLive()
    const finishRefresh = delayVoiceRefresh(cb)
    await user.click(screen.getByRole('button', { name: '切換到文字' }))
    const pending = makeSummary({ status: 'pending', stance: null, reasons: null, completed_at: null })
    server.use(
      http.post('/api/conversations/c1/end', () => HttpResponse.json(pending, { status: 202 })),
      http.get('/api/conversations/c1', () => HttpResponse.json(makeDetail({ status: 'ended', voice_realtime: true }))),
      http.get('/api/conversations/c1/summary', () => HttpResponse.json(pending)),
    )
    await user.click(screen.getByRole('button', { name: '結束討論' }))
    await user.click(await screen.findByRole('button', { name: '結束並產生總結' }))
    await user.click(await screen.findByRole('button', { name: '回顧對話' }))
    expect(await screen.findByText('這場對話已結束，只能閱讀。')).toBeInTheDocument()

    await finishRefresh()
    expect(screen.getByText('這場對話已結束，只能閱讀。')).toBeInTheDocument()
    expect(screen.queryByRole('textbox', { name: '訊息輸入' })).not.toBeInTheDocument()
  })

  it('keeps the newer voice turn suggestion when refreshes finish out of order', async () => {
    const { cb } = await startLive()
    const finishFirst = delayVoiceRefresh(cb)
    server.use(http.get('/api/conversations/c1', () => HttpResponse.json(makeDetail({ voice_realtime: true, suggest_end: true }))))
    act(() => cb.onSettled())
    expect(await screen.findByTestId('suggest-end')).toBeInTheDocument()

    await finishFirst()
    expect(screen.getByTestId('suggest-end')).toBeInTheDocument()
  })

  it('refreshes the usage meter after a turn', async () => {
    const { cb } = await startLive()
    const stale = vi.fn()
    window.addEventListener(AI_USAGE_STALE_EVENT, stale)
    act(() => cb.onSettled())
    window.removeEventListener(AI_USAGE_STALE_EVENT, stale)
    expect(stale).toHaveBeenCalledTimes(1)
  })

  it('cannot start while the last student message is unanswered', async () => {
    const messages = [makeMessage({ id: 'm1', role: 'student', content: '還沒有回覆的訊息' })]
    renderPage(makeDetail({ voice_realtime: true }, messages))
    expect(await startButton()).toBeDisabled()
    expect(await screen.findByRole('button', { name: '重試' })).toBeInTheDocument()
  })

  it('the speak button interrupts the AI', async () => {
    const { user, cb } = await startLive()
    act(() => cb.onPhase('speaking'))
    await user.click(screen.getByRole('button', { name: '停止播放' }))
    expect(session.interrupt).toHaveBeenCalled()
  })

  it('has no barge-in switch and always starts interruptible', async () => {
    await startLive()
    expect(screen.queryByRole('switch', { name: /打斷/ })).not.toBeInTheDocument()
  })

  it('stops a message replay before the server voice session starts (#1025)', async () => {
    // 重播用的是另一個播放器；不先停掉，舊訊息會一直唸到即時語音裡，那時重播鈕已經不見、停不掉
    const cancel = vi.fn()
    Object.assign(window, {
      speechSynthesis: {
        getVoices: () => [{ lang: 'zh-TW', name: 'tw' }],
        addEventListener: () => {},
        removeEventListener: () => {},
        speak: (u: { onstart?: () => void }) => u.onstart?.(),
        cancel,
      },
    })
    Object.assign(globalThis, { SpeechSynthesisUtterance: class { lang = ''; voice = null; text: string; constructor(text: string) { this.text = text } } })
    const user = userEvent.setup()
    renderPage(makeDetail({ voice_realtime: true }, [makeMessage({ id: 'a1', role: 'ai', content: '舊的追問' })]))
    await user.click(await screen.findByRole('button', { name: '重播' }))
    await screen.findByRole('button', { name: '停止播放' })
    await user.click(await startButton())
    expect(cancel).toHaveBeenCalled()
    expect(createRealtimeSession).toHaveBeenCalled()
    delete (window as unknown as Record<string, unknown>).speechSynthesis
    delete (globalThis as unknown as Record<string, unknown>).SpeechSynthesisUtterance
  })

  it('ends with the button and frees the input', async () => {
    const { user } = await startLive()
    await user.click(screen.getByRole('button', { name: '切換到文字' }))
    expect(session.close).toHaveBeenCalled()
    expect(screen.getByRole('textbox')).toBeEnabled()
  })

  it('falls back to browser voice when the service cannot be reached, and stops trying', async () => {
    const { user, cb } = await startLive()
    act(() => cb.onClosed('unreachable'))
    expect(await screen.findByText(/已改用瀏覽器語音/, { ignore: NOTICE_IGNORE })).toBeInTheDocument()
    // jsdom 沒有語音辨識，瀏覽器語音會直接結束；再按一次也不會重連
    await user.click(await startButton())
    expect(createRealtimeSession).toHaveBeenCalledTimes(1)
  })

  it('marks a failed turn for retry and stops the voice session', async () => {
    const { cb } = await startLive()
    act(() => {
      cb.onPhase('listening')
      cb.onTranscript('合成的語音發言')
    })
    await screen.findByText('合成的語音發言')
    act(() => cb.onReplyDelta('唸到一半'))
    await screen.findByText('唸到一半')
    act(() => {
      cb.onReplyFailed()
      cb.onReplyEnd()
      cb.onClosed('replyFailed')
    })
    expect(await screen.findByText(/這一輪沒有成功/, { ignore: NOTICE_IGNORE })).toBeInTheDocument()
    expect(await screen.findByRole('button', { name: '重試' })).toBeInTheDocument()
    expect(await startButton()).toBeDisabled()
  })


  it('tells the student the classroom AI is unavailable and offers a retry', async () => {
    const { cb } = await startLive()
    act(() => {
      cb.onPhase('listening')
      cb.onTranscript('合成的語音發言')
    })
    await screen.findByText('合成的語音發言')
    act(() => {
      cb.onReplyFailed()
      cb.onReplyEnd()
      cb.onClosed('classroomUnavailable')
    })
    expect(await screen.findByText(/這個教室的蘇格拉底暫時無法使用/, { ignore: NOTICE_IGNORE })).toBeInTheDocument()
    expect(await screen.findByRole('button', { name: '重試' })).toBeInTheDocument()
  })
  it('offers a restart after a dropped connection', async () => {
    const { cb } = await startLive()
    act(() => cb.onClosed('lost'))
    expect(await screen.findByText(/語音連線中斷了/, { ignore: NOTICE_IGNORE })).toBeInTheDocument()
    expect(screen.getByRole('textbox')).toBeEnabled()
    expect(await startButton()).toBeEnabled()
  })

  it.each([
    ['noSpeech', /沒有聽到內容/],
    ['recognitionFailed', /這句話沒有辨識成功/],
    ['turnFailed', /蘇格拉底這一輪沒有回覆成功，語音還在進行/],
    ['reconnected', /已自動重新連上/],
  ] as const)('keeps the voice session on and tells the student about %s', async (notice, text) => {
    const { cb } = await startLive()
    act(() => cb.onNotice(notice))
    expect(await screen.findByText(text, { ignore: NOTICE_IGNORE })).toBeInTheDocument()
    expect(session.close).not.toHaveBeenCalled()
    expect(await screen.findByRole('button', { name: '切換到文字' })).toBeInTheDocument()
  })

  it('clears a “say it again” reminder as soon as the student speaks again', async () => {
    const { cb } = await startLive()
    act(() => cb.onNotice('noSpeech'))
    await screen.findByText(/沒有聽到內容/, { ignore: NOTICE_IGNORE })
    act(() => {
      cb.onPhase('listening')
      cb.onTranscript('合成的語音發言')
    })
    await waitFor(() => expect(screen.queryByText(/沒有聽到內容/, { ignore: NOTICE_IGNORE })).not.toBeInTheDocument())
  })

  it('does not clear a real failure notice when the student speaks', async () => {
    const { cb } = await startLive()
    act(() => cb.onClosed('lost'))
    await screen.findByText(/語音連線中斷了/, { ignore: NOTICE_IGNORE })
    expect(screen.getByText(/語音連線中斷了/, { ignore: NOTICE_IGNORE })).toBeInTheDocument()
  })

  it('explains a denied microphone without falling back', async () => {
    const { cb } = await startLive()
    act(() => cb.onClosed('permission'))
    expect(await screen.findByText(/請在瀏覽器允許麥克風權限/, { ignore: NOTICE_IGNORE })).toBeInTheDocument()
    expect(screen.queryByText(/已改用瀏覽器語音/, { ignore: NOTICE_IGNORE })).not.toBeInTheDocument()
  })

})
