import { act, screen, waitFor, within } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { http, HttpResponse } from 'msw'
import { Route, Routes } from 'react-router'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { ConversationPage } from '@/features/chat/conversation-page'
import { makeDetail } from '@/features/chat/test-data'
import type { Lang } from '@/i18n/define'
import {
  createBrowserRecognizer,
  pickRecognitionSource,
  type RecognizerEvents,
} from '@/features/chat/voice/recognizer'
import { createSpeaker } from '@/features/chat/voice/speaker'
import { AI_USAGE_STALE_EVENT } from '@/lib/ai-usage-events'
import { FakeAudioContext, FakeWorkletNode, feed, installAudioGraph, installMediaDevices, noiseSource, removeMediaDevices, voicedSource } from '@/test/fake-audio'
import { apiError, makeMe, mockMe, renderApp } from '@/test/render'
import { server } from '@/test/server'

// 一次性的語音提示用 Toast：畫面那份之外還有一份給螢幕閱讀器，退場動畫期間也還在 DOM 裡；查提示時只看畫面上那份
const NOTICE_IGNORE = '.sr-only, .vedute-toast[data-exiting] p, script, style'

vi.mock('@/features/chat/voice/config', async (orig) => ({
  ...(await orig<typeof import('@/features/chat/voice/config')>()),
  SILENCE_MS: 30,
  COUNTDOWN_MS: 30,
}))

type ResultEvent = { results: (ArrayLike<{ transcript: string }> & { isFinal: boolean })[] }

class FakeRecognition {
  static instances: FakeRecognition[] = []
  lang = ''
  continuous = false
  interimResults = false
  onresult: ((e: ResultEvent) => void) | null = null
  onerror: ((e: { error: string }) => void) | null = null
  onend: (() => void) | null = null
  started = 0
  constructor() {
    FakeRecognition.instances.push(this)
  }
  start() {
    this.started += 1
  }
  stop() {
    queueMicrotask(() => this.onend?.())
  }
  abort() {
    queueMicrotask(() => this.onend?.())
  }
  say(text: string, isFinal = true) {
    this.onresult?.({ results: [Object.assign([{ transcript: text }], { isFinal })] })
  }
  fail(error: string) {
    this.onerror?.({ error })
  }
  static get last() {
    return FakeRecognition.instances[FakeRecognition.instances.length - 1]
  }
}

function installRecognition() {
  FakeRecognition.instances = []
  Object.assign(window, { SpeechRecognition: FakeRecognition })
}

function removeRecognition() {
  delete (window as unknown as Record<string, unknown>).SpeechRecognition
  delete (window as unknown as Record<string, unknown>).webkitSpeechRecognition
}

class FakeUtterance {
  voice: unknown
  lang = ''
  text: string
  onstart: (() => void) | null = null
  onend: (() => void) | null = null
  onerror: ((e: { error: string }) => void) | null = null
  constructor(text: string) {
    this.text = text
  }
}

type FakeVoice = { lang: string; name: string }

function installSynthesis(voices: FakeVoice[], opts: { autoEnd?: boolean } = { autoEnd: true }) {
  const spoken: { text: string; lang: string }[] = []
  let current: FakeUtterance | undefined
  const synth = {
    getVoices: () => voices,
    addEventListener: () => {},
    removeEventListener: () => {},
    speak: (u: FakeUtterance) => {
      current = u
      spoken.push({ text: u.text, lang: u.lang })
      u.onstart?.()
      if (opts.autoEnd) setTimeout(() => u.onend?.(), 5)
    },
    cancel: vi.fn(() => {
      current?.onerror?.({ error: 'canceled' })
    }),
  }
  Object.assign(window, { speechSynthesis: synth })
  Object.assign(globalThis, { SpeechSynthesisUtterance: FakeUtterance })
  return { spoken, synth, endCurrent: () => current?.onend?.() }
}

function removeSynthesis() {
  delete (window as unknown as Record<string, unknown>).speechSynthesis
  delete (globalThis as unknown as Record<string, unknown>).SpeechSynthesisUtterance
}

beforeEach(() => {
  removeRecognition()
  removeSynthesis()
  sessionStorage.clear()
})
afterEach(() => {
  removeRecognition()
  removeSynthesis()
  sessionStorage.clear()
})

function events(): RecognizerEvents & { texts: [string, boolean][]; errors: string[]; ends: number } {
  const e = {
    texts: [] as [string, boolean][],
    errors: [] as string[],
    ends: 0,
    onText: (t: string, f: boolean) => e.texts.push([t, f]),
    onError: (k: string) => e.errors.push(k),
    onEnd: () => (e.ends += 1),
  }
  return e
}

describe('speech recognition engine choice (S-05.3)', () => {
  it('uses the browser when it has SpeechRecognition and OpenAI when it does not', () => {
    expect(pickRecognitionSource()).toBe('speech-openai')
    installRecognition()
    expect(pickRecognitionSource()).toBe('speech-browser')
  })

  it.each(['network', 'service-not-allowed', 'language-not-supported'])(
    'switches to OpenAI for the rest of the login after a %s error',
    (code) => {
      installRecognition()
      const ev = events()
      createBrowserRecognizer('zh-TW', ev).start()
      FakeRecognition.last!.fail(code)
      expect(ev.errors).toEqual(['fallback'])
      expect(pickRecognitionSource()).toBe('speech-openai')
    },
  )

  it('does not switch to OpenAI when the microphone permission is denied', () => {
    installRecognition()
    const ev = events()
    createBrowserRecognizer('zh-TW', ev).start()
    FakeRecognition.last!.fail('not-allowed')
    expect(ev.errors).toEqual(['permission'])
    expect(pickRecognitionSource()).toBe('speech-browser')
  })

  it('ignores silence and aborts, and restarts by itself when the browser ends recognition', () => {
    installRecognition()
    const ev = events()
    createBrowserRecognizer('es-ES', ev).start()
    const first = FakeRecognition.last
    expect(first!.lang).toBe('es-ES')
    first!.fail('no-speech')
    first!.fail('aborted')
    expect(ev.errors).toEqual([])
    first!.onend?.()
    expect(FakeRecognition.instances).toHaveLength(2)
    expect(FakeRecognition.last!.started).toBe(1)
    expect(ev.ends).toBe(0)
  })

  it('reports interim and final text and does not restart after stop', async () => {
    installRecognition()
    const ev = events()
    const rec = createBrowserRecognizer('zh-TW', ev)
    rec!.start()
    FakeRecognition.last!.say('我覺得', false)
    FakeRecognition.last!.say('我覺得應該', true)
    expect(ev.texts).toEqual([
      ['我覺得', false],
      ['我覺得應該', true],
    ])
    rec!.stop()
    await waitFor(() => expect(ev.ends).toBe(1))
    expect(FakeRecognition.instances).toHaveLength(1)
  })
})

describe('speech synthesis (S-05.3)', () => {
  it('prefers an exact-region voice, then any voice of the same language', async () => {
    const { spoken } = installSynthesis([
      { lang: 'zh-CN', name: 'cn' },
      { lang: 'zh-TW', name: 'tw' },
    ])
    await createSpeaker('zh-TW', 'zh-TW').speak('你好')
    expect(spoken).toEqual([{ text: '你好', lang: 'zh-TW' }])

    removeSynthesis()
    const second = installSynthesis([{ lang: 'es-MX', name: 'mx' }])
    await createSpeaker('es-ES', 'es').speak('hola')
    expect(second.spoken).toEqual([{ text: 'hola', lang: 'es-MX' }])
  })

  it('stops playback on request', async () => {
    installSynthesis([{ lang: 'en-US', name: 'us' }], { autoEnd: false })
    const speaker = createSpeaker('en-US', 'en')
    const done = speaker.speak('hello')
    await Promise.resolve()
    await new Promise((r) => setTimeout(r, 0))
    speaker.stop()
    expect(await done).toBe(false)
  })

  it('falls back to the backend when the browser has no voice for the language', async () => {
    installSynthesis([{ lang: 'ja-JP', name: 'jp' }])
    let body: unknown
    server.use(
      http.post('/api/voice/speech', async ({ request }) => {
        body = await request.json()
        return new HttpResponse(new Uint8Array([1, 2, 3]), { headers: { 'Content-Type': 'audio/mpeg' } })
      }),
    )
    const played: string[] = []
    class FakeAudio {
      onended: (() => void) | null = null
      onerror: (() => void) | null = null
      constructor(src: string) {
        played.push(src)
      }
      play() {
        setTimeout(() => this.onended?.(), 0)
        return Promise.resolve()
      }
      pause() {}
    }
    vi.stubGlobal('Audio', FakeAudio)
    const create = vi.fn(() => 'blob:fake')
    URL.createObjectURL = create
    URL.revokeObjectURL = vi.fn()
    expect(await createSpeaker('zh-TW', 'zh-TW').speak('你好')).toBe(true)
    expect(body).toEqual({ text: '你好', language: 'zh-TW' })
    expect(played).toEqual(['blob:fake'])
    vi.unstubAllGlobals()
  })

  it('stays silent when stopped while the voices are still loading (S-05.5)', async () => {
    const { synth, spoken } = installSynthesis([])
    const voices = [{ lang: 'zh-TW', name: 'tw' }]
    let loaded: () => void = () => {}
    synth.getVoices = () => []
    synth.addEventListener = ((_: string, fn: () => void) => {
      loaded = fn
    }) as typeof synth.addEventListener
    const speaker = createSpeaker('zh-TW', 'zh-TW')
    const done = speaker.speak('太晚了')
    await new Promise((r) => setTimeout(r, 0))
    speaker.stop()
    expect(await done).toBe(false)
    synth.getVoices = () => voices
    loaded()
    await new Promise((r) => setTimeout(r, 0))
    expect(spoken).toEqual([])
  })

  it('never plays backend audio that arrives after a stop (S-05.5)', async () => {
    let release: () => void = () => {}
    const gate = new Promise<void>((r) => (release = r))
    server.use(
      http.post('/api/voice/speech', async () => {
        await gate
        return new HttpResponse(new Uint8Array([1]), { headers: { 'Content-Type': 'audio/mpeg' } })
      }),
    )
    const played: string[] = []
    vi.stubGlobal(
      'Audio',
      class {
        constructor(src: string) {
          played.push(src)
        }
      },
    )
    const speaker = createSpeaker('zh-TW', 'zh-TW')
    const done = speaker.speak('太晚了')
    await new Promise((r) => setTimeout(r, 10))
    speaker.stop()
    expect(await done).toBe(false)
    release()
    await new Promise((r) => setTimeout(r, 10))
    expect(played).toEqual([])
    vi.unstubAllGlobals()
  })

  it('a new reply replaces the one still playing', async () => {
    const { spoken } = installSynthesis([{ lang: 'zh-TW', name: 'tw' }], { autoEnd: false })
    const speaker = createSpeaker('zh-TW', 'zh-TW')
    const first = speaker.speak('舊的回覆')
    await new Promise((r) => setTimeout(r, 0))
    void speaker.speak('新的回覆')
    expect(await first).toBe(false)
    await new Promise((r) => setTimeout(r, 0))
    expect(spoken.map((u) => u.text)).toEqual(['舊的回覆', '新的回覆'])
  })

  it('refreshes the AI usage display after backend speech, even when it fails (S-03)', async () => {
    const stale = vi.fn()
    window.addEventListener(AI_USAGE_STALE_EVENT, stale)
    server.use(http.post('/api/voice/speech', () => apiError(503, 'voice_unavailable')))
    await expect(createSpeaker('zh-TW', 'zh-TW').speak('你好')).rejects.toThrow()
    window.removeEventListener(AI_USAGE_STALE_EVENT, stale)
    expect(stale).toHaveBeenCalledTimes(1)
  })

  it('ignores a start event that arrives after a stop', async () => {
    const { synth } = installSynthesis([{ lang: 'zh-TW', name: 'tw' }])
    let utterance: FakeUtterance | undefined
    synth.speak = (u: FakeUtterance) => {
      utterance = u
    }
    const onStart = vi.fn()
    const speaker = createSpeaker('zh-TW', 'zh-TW')
    const done = speaker.speak('你好', onStart)
    await new Promise((r) => setTimeout(r, 0))
    speaker.stop()
    await done
    utterance?.onstart?.()
    expect(onStart).not.toHaveBeenCalled()
  })

  it('reports when and how playback really started', async () => {
    installSynthesis([{ lang: 'zh-TW', name: 'tw' }])
    const onStart = vi.fn()
    await createSpeaker('zh-TW', 'zh-TW').speak('你好', onStart)
    expect(onStart).toHaveBeenCalledExactlyOnceWith('synthesis')
  })

  it('speaks sentences as they arrive and opens the turn only once', async () => {
    const { spoken, endCurrent } = installSynthesis([{ lang: 'zh-TW', name: 'tw' }], { autoEnd: false })
    const onStart = vi.fn()
    const turn = createSpeaker('zh-TW', 'zh-TW').open(onStart)
    turn.say('第一句。')
    await waitFor(() => expect(spoken).toHaveLength(1))
    turn.say('第二句。')
    endCurrent()
    await waitFor(() => expect(spoken.map((s) => s.text)).toEqual(['第一句。', '第二句。']))
    expect(onStart).toHaveBeenCalledTimes(1)
    turn.end()
    endCurrent()
    await expect(turn.finished).resolves.toBe(true)
  })

  it('refuses later sentences once the turn has been stopped', async () => {
    const { spoken } = installSynthesis([{ lang: 'zh-TW', name: 'tw' }], { autoEnd: false })
    const speaker = createSpeaker('zh-TW', 'zh-TW')
    const turn = speaker.open()
    turn.say('第一句。')
    await waitFor(() => expect(spoken).toHaveLength(1))
    speaker.stop()
    await expect(turn.finished).resolves.toBe(false)
    expect(turn.say('太晚了。')).toBe(false)
    await new Promise((r) => setTimeout(r, 10))
    expect(spoken).toHaveLength(1)
  })

  function installBackendSpeech({ selfHosted = false } = {}) {
    installSynthesis([])
    const bodies: { text: string }[] = []
    const headers: Record<string, string> = { 'Content-Type': 'audio/mpeg' }
    if (selfHosted) headers['X-Speech-Pacing'] = 'sentence'
    server.use(
      http.post('/api/voice/speech', async ({ request }) => {
        bodies.push((await request.json()) as { text: string })
        return new HttpResponse(new Blob(['mp3']), { headers })
      }),
    )
    const playing: { end: () => void }[] = []
    class FakeAudio {
      onended: (() => void) | null = null
      onerror: (() => void) | null = null
      play() {
        playing.push({ end: () => this.onended?.() })
        return Promise.resolve()
      }
      pause() {}
    }
    vi.stubGlobal('Audio', FakeAudio)
    URL.createObjectURL = vi.fn(() => 'blob:fake')
    URL.revokeObjectURL = vi.fn()
    return { bodies, playing }
  }

  it('stays within the request cap when generation is slower than playback', async () => {
    const { bodies, playing } = installBackendSpeech()
    const turn = createSpeaker('zh-TW', 'zh-TW').open()
    for (const [i, sentence] of ['一。', '二。', '三。', '四。', '五。', '六。'].entries()) {
      turn.say(sentence)
      if (i < 2) {
        await waitFor(() => expect(playing).toHaveLength(i + 1))
        playing[i]!.end()
      }
      await new Promise((r) => setTimeout(r, 5))
    }
    expect(bodies.map((b) => b.text)).toEqual(['一。', '二。'])
    turn.end()
    await waitFor(() => expect(playing).toHaveLength(3))
    expect(bodies.map((b) => b.text)).toEqual(['一。', '二。', '三。 四。 五。 六。'])
    playing[2]!.end()
    await expect(turn.finished).resolves.toBe(true)
    vi.unstubAllGlobals()
  })

  it('has no request cap on a self-hosted backend: every sentence is its own request', async () => {
    const { bodies, playing } = installBackendSpeech({ selfHosted: true })
    const turn = createSpeaker('zh-TW', 'zh-TW').open()
    const sentences = ['一。', '二。', '三。', '四。', '五。', '六。']
    for (const [i, sentence] of sentences.entries()) {
      turn.say(sentence)
      await waitFor(() => expect(playing).toHaveLength(i + 1))
      playing[i]!.end()
    }
    turn.end()
    await expect(turn.finished).resolves.toBe(true)
    expect(bodies.map((b) => b.text)).toEqual(sentences)
    vi.unstubAllGlobals()
  })

  it('never merges waiting sentences on a self-hosted backend, even in the next reply', async () => {
    const { bodies, playing } = installBackendSpeech({ selfHosted: true })
    const speaker = createSpeaker('zh-TW', 'zh-TW')
    const first = speaker.open()
    first!.say('一。')
    first!.say('二。')
    first!.say('三。')
    first!.end()
    for (const i of [0, 1, 2]) {
      await waitFor(() => expect(playing).toHaveLength(i + 1))
      playing[i]!.end()
    }
    await first.finished
    expect(bodies.map((b) => b.text)).toEqual(['一。', '二。', '三。'])

    const second = speaker.open()
    second.say('四。')
    second.say('五。')
    second.end()
    await waitFor(() => expect(playing).toHaveLength(4))
    playing[3]!.end()
    await waitFor(() => expect(playing).toHaveLength(5))
    playing[4]!.end()
    await second.finished
    expect(bodies.map((b) => b.text)).toEqual(['一。', '二。', '三。', '四。', '五。'])
    vi.unstubAllGlobals()
  })

  it('gives each reply its own request cap', async () => {
    const { bodies, playing } = installBackendSpeech()
    const speaker = createSpeaker('zh-TW', 'zh-TW')
    const first = speaker.open()
    first!.say('一。')
    await waitFor(() => expect(playing).toHaveLength(1))
    playing[0]!.end()
    first!.say('二。')
    await waitFor(() => expect(playing).toHaveLength(2))
    first!.end()
    playing[1]!.end()
    await first.finished

    const second = speaker.open()
    second.say('新的一句。')
    await waitFor(() => expect(playing).toHaveLength(3))
    expect(bodies).toHaveLength(3)
    speaker.stop()
    vi.unstubAllGlobals()
  })

  it('spends one request when the whole reply arrives before the first sentence is spoken', async () => {
    const { bodies, playing } = installBackendSpeech()
    const pending = createSpeaker('zh-TW', 'zh-TW').speak('一次唸完的回覆。')
    await waitFor(() => expect(playing).toHaveLength(1))
    playing[0]!.end()
    await pending
    expect(bodies).toHaveLength(1)
    vi.unstubAllGlobals()
  })

  it('merges sentences that wait for the backend, so a reply costs few AI calls', async () => {
    const { bodies, playing } = installBackendSpeech()
    const turn = createSpeaker('zh-TW', 'zh-TW').open()
    turn.say('第一句。')
    await waitFor(() => expect(playing).toHaveLength(1))
    turn.say('第二句。')
    turn.say('第三句。')
    turn.end()
    playing[0]!.end()
    await waitFor(() => expect(playing).toHaveLength(2))
    expect(bodies.map((b) => b.text)).toEqual(['第一句。', '第二句。 第三句。'])
    playing[1]!.end()
    await expect(turn.finished).resolves.toBe(true)
    vi.unstubAllGlobals()
  })

  it('rejects when neither the browser nor the backend can speak', async () => {
    server.use(http.post('/api/voice/speech', () => apiError(503, 'voice_unavailable')))
    await expect(createSpeaker('zh-TW', 'zh-TW').speak('你好')).rejects.toThrow()
  })
})

const sse = (...frames: string[]) =>
  new HttpResponse(
    new ReadableStream<Uint8Array>({
      start(c) {
        const enc = new TextEncoder()
        for (const f of frames) c.enqueue(enc.encode(f))
        c.close()
      },
    }),
    { headers: { 'Content-Type': 'text/event-stream' } },
  )
const delta = (text: string) => `event: delta\ndata: ${JSON.stringify({ text })}\n\n`
const done = `event: done\ndata: ${JSON.stringify({ message_id: 'ai-1', question_type: null, suggest_end: false })}\n\n`

type Posted = { content: string; source: string }

function mockChat(lang: string = 'zh-TW', reply = 'AI 的追問') {
  const posted: Posted[] = []
  server.use(
    http.get('/api/conversations/c1', () => HttpResponse.json(makeDetail({ language: lang }, []))),
    http.post('/api/conversations/c1/messages', async ({ request }) => {
      const body = (await request.json()) as Posted
      posted.push(body)
      const saved = { id: `srv-${posted.length}`, role: 'student', ...body, question_type: null, created_at: '2026-03-05T08:01:00Z', auto_ended: false }
      return sse(`event: message\ndata: ${JSON.stringify(saved)}\n\n`, delta(reply), done)
    }),
  )
  return posted
}

function mockStreamingChat() {
  const enc = new TextEncoder()
  const posted: Posted[] = []
  let stream: ReadableStreamDefaultController<Uint8Array> | undefined
  server.use(
    http.get('/api/conversations/c1', () => HttpResponse.json(makeDetail({ language: 'zh-TW' }, []))),
    http.post('/api/conversations/c1/messages', async ({ request }) => {
      const body = (await request.json()) as Posted
      posted.push(body)
      const saved = { id: `srv-${posted.length}`, role: 'student', ...body, question_type: null, created_at: '2026-03-05T08:01:00Z', auto_ended: false }
      return new HttpResponse(
        new ReadableStream<Uint8Array>({
          start(c) {
            stream = c
            c.enqueue(enc.encode(`event: message\ndata: ${JSON.stringify(saved)}\n\n`))
          },
        }),
        { headers: { 'Content-Type': 'text/event-stream' } },
      )
    }),
  )
  return {
    posted,
    push: (frame: string) => stream?.enqueue(enc.encode(frame)),
    finish: () => {
      stream?.enqueue(enc.encode(done))
      stream?.close()
    },
    fail: () => {
      stream?.enqueue(enc.encode('event: error\ndata: {"code":"ai_unavailable"}\n\n'))
      stream?.close()
    },
  }
}

function renderChat(lang: Lang = 'zh-TW') {
  mockMe(makeMe({ student: true }, { language: lang }))
  return renderApp(
    <Routes>
      <Route path="/conversations/:id" element={<ConversationPage />} />
    </Routes>,
    { route: '/conversations/c1', lang },
  )
}

const input = () => screen.findByRole('textbox', { name: '訊息輸入' })

describe('voice input (S-05.1: confirm before sending)', () => {
  it('dictates into the same textarea and shows recording on the microphone itself (#1025)', async () => {
    installRecognition()
    mockChat()
    renderChat()
    const textarea = await input()
    await userEvent.click(screen.getByRole('button', { name: '語音輸入', pressed: false }))
    const mic = await screen.findByRole('button', { name: '結束錄音', pressed: true })
    FakeRecognition.last!.say('我支持拉桿', true)
    await waitFor(() => expect(textarea).toHaveValue('我支持拉桿'))
    expect(screen.getByRole('textbox', { name: '訊息輸入' })).toBe(textarea)
    expect(screen.getByRole('button', { name: '送出' })).toBeInTheDocument()
    expect(screen.queryByTestId('voice-row')).not.toBeInTheDocument()
    await userEvent.click(mic)
    expect(screen.getByRole('button', { name: '語音輸入', pressed: false })).toBeInTheDocument()
    expect(screen.getByRole('textbox', { name: '訊息輸入' })).toBe(textarea)
  })

  it.each(['button', 'Enter'])('keeps dictation on without carrying sent speech into the next turn (%s)', async (method) => {
    installRecognition()
    const posted = mockChat()
    renderChat()
    const textarea = await input()
    await userEvent.type(textarea, '我認為')
    await userEvent.click(screen.getByRole('button', { name: '語音輸入' }))
    const first = FakeRecognition.last!
    act(() => first.say('應該拉桿'))
    expect(textarea).toHaveValue('我認為 應該拉桿')
    if (method === 'button') await userEvent.click(screen.getByRole('button', { name: '送出' }))
    else await userEvent.type(textarea, '{Enter}')
    await screen.findByText('AI 的追問')
    expect(screen.getByRole('button', { name: '結束錄音', pressed: true })).toBeInTheDocument()
    act(() => first.say('應該拉桿。'))
    expect(textarea).toHaveValue('')
    act(() => FakeRecognition.last!.say('因為可以救人'))
    expect(textarea).toHaveValue('因為可以救人')
    await userEvent.click(screen.getByRole('button', { name: '送出' }))
    await waitFor(() => expect(posted.map((m) => m.content)).toEqual(['我認為 應該拉桿', '因為可以救人']))
  })

  it('fills the input with the recognized text, lets the student edit it, and records the browser-speech source', async () => {
    installRecognition()
    const posted = mockChat()
    renderChat()
    await input()
    await userEvent.click(screen.getByRole('button', { name: '語音輸入' }))
    expect(FakeRecognition.last!.lang).toBe('zh-TW')
    FakeRecognition.last!.say('我支持拉桿', true)
    await waitFor(() => expect(screen.getByRole('textbox', { name: '訊息輸入' })).toHaveValue('我支持拉桿'))
    await userEvent.click(screen.getByRole('button', { name: '結束錄音' }))
    expect(posted).toEqual([])
    await userEvent.type(screen.getByRole('textbox', { name: '訊息輸入' }), '，因為救五個人')
    await userEvent.click(screen.getByRole('button', { name: '送出' }))
    await waitFor(() => expect(posted).toEqual([{ content: '我支持拉桿，因為救五個人', source: 'speech-browser', language: 'zh-TW' }]))
    expect(await screen.findByText('AI 的追問')).toBeInTheDocument()

    await userEvent.type(screen.getByRole('textbox', { name: '訊息輸入' }), '再想想')
    await userEvent.click(screen.getByRole('button', { name: '送出' }))
    await waitFor(() => expect(posted[1]).toEqual({ content: '再想想', source: 'text', language: 'zh-TW' }))
  })

  it('recognizes in the current interface language, not a fixed one (S-12.1 per-turn language)', async () => {
    installRecognition()
    mockChat('zh-TW')
    renderChat('es')
    await userEvent.click(await screen.findByRole('button', { name: 'Entrada de voz' }))
    expect(FakeRecognition.last!.lang).toBe('es-ES')
  })

  it('shows a message and keeps text input when the microphone is denied', async () => {
    installRecognition()
    mockChat()
    renderChat()
    await input()
    await userEvent.click(screen.getByRole('button', { name: '語音輸入' }))
    FakeRecognition.last!.fail('not-allowed')
    expect(await screen.findByText(/無法使用麥克風/u, { ignore: NOTICE_IGNORE })).toBeInTheDocument()
    expect(sessionStorage.getItem('voice.useOpenAi')).toBeNull()
    await userEvent.type(screen.getByRole('textbox', { name: '訊息輸入' }), '改用打字')
    expect(screen.getByRole('textbox', { name: '訊息輸入' })).toHaveValue('改用打字')
  })

  it('uses the OpenAI fallback when the browser has no speech recognition', async () => {
    const posted = mockChat()
    let upload: { type: string; size: number; url: string } | undefined
    server.use(
      http.post('/api/voice/transcribe', async ({ request }) => {
        const buf = await request.arrayBuffer()
        upload = { type: request.headers.get('content-type') ?? '', size: buf.byteLength, url: request.url }
        return HttpResponse.json({ text: '備援辨識的文字' })
      }),
    )
    const { tracks, getUserMedia } = installMediaDevices()
    class FakeRecorder {
      static isTypeSupported = () => true
      state: 'inactive' | 'recording' = 'inactive'
      mimeType = 'audio/webm'
      ondataavailable: ((e: { data: Blob }) => void) | null = null
      onstop: (() => void) | null = null
      start() {
        this.state = 'recording'
      }
      stop() {
        this.state = 'inactive'
        this.ondataavailable?.({ data: new Blob([new Uint8Array(10)], { type: 'audio/webm' }) })
        this.onstop?.()
      }
    }
    vi.stubGlobal('MediaRecorder', FakeRecorder)
    renderChat()
    await input()
    await userEvent.click(screen.getByRole('button', { name: '語音輸入' }))
    await userEvent.click(await screen.findByRole('button', { name: '結束錄音' }))
    await waitFor(() => expect(screen.getByRole('textbox', { name: '訊息輸入' })).toHaveValue('備援辨識的文字'))
    expect(upload).toMatchObject({ type: 'audio/webm', size: 10 })
    expect(upload?.url).toContain('language=zh-TW')
    expect(tracks[0]!.stop).toHaveBeenCalled()
    expect(getUserMedia).toHaveBeenCalledWith({ audio: { echoCancellation: true, noiseSuppression: true, autoGainControl: true } })
    await userEvent.click(screen.getByRole('button', { name: '送出' }))
    await waitFor(() => expect(posted).toEqual([{ content: '備援辨識的文字', source: 'speech-openai', language: 'zh-TW' }]))
    vi.unstubAllGlobals()
    removeMediaDevices()
  })

  it('offers 說話 to resume when a recognition error pauses the voice conversation (#1025)', async () => {
    installRecognition()
    installSynthesis([{ lang: 'zh-TW', name: 'tw' }])
    const posted = mockChat()
    renderChat()
    await input()
    await userEvent.click(screen.getByRole('button', { name: '切換到語音對話' }))
    const row = await screen.findByTestId('voice-row')
    const first = FakeRecognition.last
    first!.fail('bad-grammar')
    // 暫停時狀態區給「說話」，按下重新開始聆聽，不必離開再進語音模式
    await userEvent.click(await within(row).findByRole('button', { name: '說話' }))
    await waitFor(() => expect(FakeRecognition.last).not.toBe(first))
    FakeRecognition.last!.say('重新開始後的話', true)
    await waitFor(() => expect(posted).toEqual([{ content: '重新開始後的話', source: 'speech-browser', language: 'zh-TW' }]))
    expect(within(row).queryByRole('button', { name: '說話' })).not.toBeInTheDocument()
  })

  it('keeps a finish button in voice mode with the OpenAI fallback even when auto-send is on (#1025)', async () => {
    // 備援辨識要等錄音停止才上傳、才有文字，停頓偵測不會觸發，自動送出開著也要能手動結束這段錄音
    const posted = mockChat()
    server.use(http.post('/api/voice/transcribe', () => HttpResponse.json({ text: '備援的一段話' })))
    installMediaDevices()
    class FakeRecorder {
      static isTypeSupported = () => true
      state: 'inactive' | 'recording' = 'inactive'
      mimeType = 'audio/webm'
      ondataavailable: ((e: { data: Blob }) => void) | null = null
      onstop: (() => void) | null = null
      start() {
        this.state = 'recording'
      }
      stop() {
        this.state = 'inactive'
        this.ondataavailable?.({ data: new Blob([new Uint8Array(10)], { type: 'audio/webm' }) })
        this.onstop?.()
      }
    }
    vi.stubGlobal('MediaRecorder', FakeRecorder)
    renderChat()
    await input()
    await userEvent.click(screen.getByRole('button', { name: '切換到語音對話' }))
    const row = await screen.findByTestId('voice-row')
    await userEvent.click(await within(row).findByRole('button', { name: '立即送出' }))
    await waitFor(() => expect(posted).toEqual([{ content: '備援的一段話', source: 'speech-openai', language: 'zh-TW' }]))
    vi.unstubAllGlobals()
    removeMediaDevices()
  })

  it('marks the microphone busy while the fallback transcription is in flight (#1025)', async () => {
    mockChat()
    let release!: () => void
    const gate = new Promise<void>((r) => { release = r })
    server.use(http.post('/api/voice/transcribe', async () => {
      await gate
      return HttpResponse.json({ text: '慢慢辨識的字' })
    }))
    installMediaDevices()
    class FakeRecorder {
      static isTypeSupported = () => true
      state: 'inactive' | 'recording' = 'inactive'
      mimeType = 'audio/webm'
      ondataavailable: ((e: { data: Blob }) => void) | null = null
      onstop: (() => void) | null = null
      start() {
        this.state = 'recording'
      }
      stop() {
        this.state = 'inactive'
        this.ondataavailable?.({ data: new Blob([new Uint8Array(10)], { type: 'audio/webm' }) })
        this.onstop?.()
      }
    }
    vi.stubGlobal('MediaRecorder', FakeRecorder)
    renderChat()
    await input()
    await userEvent.click(screen.getByRole('button', { name: '語音輸入' }))
    await userEvent.click(await screen.findByRole('button', { name: '結束錄音' }))
    // 上傳辨識中再按一次會把錄音丟掉：停用並標示忙碌
    const mic = await screen.findByRole('button', { name: '語音輸入' })
    await waitFor(() => expect(mic).toBeDisabled())
    expect(mic).toHaveAttribute('aria-busy', 'true')
    release()
    await waitFor(() => expect(screen.getByRole('textbox', { name: '訊息輸入' })).toHaveValue('慢慢辨識的字'))
    expect(mic).toBeEnabled()
    vi.unstubAllGlobals()
    removeMediaDevices()
  })

  it('tells the student to type when the fallback service is not enabled', async () => {
    mockChat()
    server.use(http.post('/api/voice/transcribe', () => apiError(503, 'voice_unavailable')))
    installMediaDevices()
    class FakeRecorder {
      static isTypeSupported = () => true
      state: 'inactive' | 'recording' = 'inactive'
      mimeType = 'audio/webm'
      ondataavailable: ((e: { data: Blob }) => void) | null = null
      onstop: (() => void) | null = null
      start() {
        this.state = 'recording'
      }
      stop() {
        this.state = 'inactive'
        this.ondataavailable?.({ data: new Blob([new Uint8Array(4)]) })
        this.onstop?.()
      }
    }
    vi.stubGlobal('MediaRecorder', FakeRecorder)
    renderChat()
    await input()
    await userEvent.click(screen.getByRole('button', { name: '語音輸入' }))
    await userEvent.click(await screen.findByRole('button', { name: '結束錄音' }))
    expect(await screen.findByText(/目前無法使用語音/u, { ignore: NOTICE_IGNORE })).toBeInTheDocument()
    vi.unstubAllGlobals()
    removeMediaDevices()
  })
})

describe('voice conversation (S-05.2: turn taking)', () => {
  it('starts in text mode; the send spot switches to voice while the input is empty (#1025)', async () => {
    installRecognition()
    installSynthesis([{ lang: 'zh-TW', name: 'tw' }])
    mockChat()
    renderChat()
    const textarea = await input()
    expect(screen.queryByRole('tablist')).not.toBeInTheDocument()
    expect(screen.getByRole('button', { name: '切換到語音對話' })).toBeInTheDocument()
    expect(screen.queryByRole('button', { name: '送出' })).not.toBeInTheDocument()
    await userEvent.type(textarea, '我')
    expect(screen.getByRole('button', { name: '送出' })).toBeInTheDocument()
    expect(screen.queryByRole('button', { name: '切換到語音對話' })).not.toBeInTheDocument()
    expect(screen.getByRole('button', { name: '語音輸入' })).toBeInTheDocument()
    await userEvent.clear(textarea)
    expect(await screen.findByRole('button', { name: '切換到語音對話' })).toBeInTheDocument()
  })

  it('voice mode fits in one row, with its settings in a popover (#1025)', async () => {
    installRecognition()
    installSynthesis([{ lang: 'zh-TW', name: 'tw' }])
    mockChat()
    renderChat()
    await input()
    await userEvent.click(screen.getByRole('button', { name: '切換到語音對話' }))
    const row = await screen.findByTestId('voice-row')
    // 最右邊的 ■ 就是結束語音、回到文字；沒有另一顆鍵盤鈕，自動送出開著時也沒有「立即送出」（2026-12-20）
    expect(within(row).getAllByRole('button').at(-1)).toHaveAccessibleName('切換到文字')
    expect(within(row).getAllByRole('button').map((b) => b.getAttribute('aria-label'))).toEqual(['語音設定', '切換到文字'])
    expect(screen.queryByRole('textbox', { name: '訊息輸入' })).not.toBeInTheDocument()
    expect(screen.queryByRole('switch', { name: '自動送出' })).not.toBeInTheDocument()
    await userEvent.click(within(row).getByRole('button', { name: '語音設定' }))
    expect(await screen.findByRole('switch', { name: '自動送出' })).toBeInTheDocument()
    expect(screen.getByRole('region', { name: '音訊診斷' })).toBeInTheDocument()
    await userEvent.keyboard('{Escape}')
    await userEvent.click(within(row).getByRole('button', { name: '切換到文字' }))
    expect(await screen.findByRole('textbox', { name: '訊息輸入' })).toBeInTheDocument()
    expect(screen.queryByTestId('voice-row')).not.toBeInTheDocument()
  })

  it('always offers replay beside each Socrates message, so switching modes does not shift the layout (#1025)', async () => {
    installRecognition()
    const { spoken } = installSynthesis([{ lang: 'zh-TW', name: 'tw' }])
    mockChat('zh-TW', 'AI 的追問')
    renderChat()
    const textarea = await input()
    await userEvent.type(textarea, '我支持拉桿')
    await userEvent.click(screen.getByRole('button', { name: '送出' }))
    const reply = (await within(screen.getByRole('log')).findByText('AI 的追問')).closest('[data-role="ai"]') as HTMLElement
    const replay = await within(reply).findByRole('button', { name: '重播' })
    await userEvent.click(replay)
    await waitFor(() => expect(spoken).toEqual([{ text: 'AI 的追問', lang: 'zh-TW' }]))
    await userEvent.click(screen.getByRole('button', { name: '切換到語音對話' }))
    expect(within(reply).getByRole('button', { name: '重播' })).toBe(replay)
  })

  it('turns the replay button into a stop button while that message plays, in text mode too (#1025)', async () => {
    installRecognition()
    const { synth } = installSynthesis([{ lang: 'zh-TW', name: 'tw' }], { autoEnd: false })
    mockChat('zh-TW', 'AI 的追問')
    renderChat()
    await userEvent.type(await input(), '我支持拉桿')
    await userEvent.click(screen.getByRole('button', { name: '送出' }))
    const reply = (await within(screen.getByRole('log')).findByText('AI 的追問')).closest('[data-role="ai"]') as HTMLElement
    await userEvent.click(await within(reply).findByRole('button', { name: '重播' }))
    const stop = await within(reply).findByRole('button', { name: '停止播放' })
    await userEvent.click(stop)
    expect(synth.cancel).toHaveBeenCalled()
    expect(await within(reply).findByRole('button', { name: '重播' })).toBeEnabled()
  })

  it.each([
    ['the dictation microphone', '語音輸入', '結束錄音'],
    ['switching to voice conversation', '切換到語音對話', '切換到文字'],
])('stops a message replay before %s starts listening (#1025)', async (_, open, listeningControl) => {
    // 不先停掉，重播的聲音會被辨識進草稿；播完時重播的後續也不能改掉正在聆聽的狀態
    installRecognition()
    const { synth, endCurrent } = installSynthesis([{ lang: 'zh-TW', name: 'tw' }], { autoEnd: false })
    mockChat('zh-TW', 'AI 的追問')
    renderChat()
    await userEvent.type(await input(), '我支持拉桿')
    await userEvent.click(screen.getByRole('button', { name: '送出' }))
    const reply = (await within(screen.getByRole('log')).findByText('AI 的追問')).closest('[data-role="ai"]') as HTMLElement
    await userEvent.click(await within(reply).findByRole('button', { name: '重播' }))
    await within(reply).findByRole('button', { name: '停止播放' })
    const listening = FakeRecognition.last
    await userEvent.click(screen.getByRole('button', { name: open }))
    expect(synth.cancel).toHaveBeenCalled()
    await waitFor(() => expect(FakeRecognition.last).not.toBe(listening))
    const rec = FakeRecognition.last
    endCurrent()
    await new Promise((r) => setTimeout(r, 50))
    expect(FakeRecognition.last).toBe(rec)
    expect(screen.getByRole('button', { name: listeningControl })).toBeInTheDocument()
  })

  it('keeps replay disabled while the microphone is on, and locks editing while a replay plays (#1025)', async () => {
    installRecognition()
    const { endCurrent } = installSynthesis([{ lang: 'zh-TW', name: 'tw' }], { autoEnd: false })
    mockChat('zh-TW', 'AI 的追問')
    renderChat()
    await userEvent.type(await input(), '我支持拉桿')
    await userEvent.click(screen.getByRole('button', { name: '送出' }))
    const reply = (await within(screen.getByRole('log')).findByText('AI 的追問')).closest('[data-role="ai"]') as HTMLElement
    const replay = await within(reply).findByRole('button', { name: '重播' })
    // 聽寫中按重播會停掉辨識、丟掉還沒送出的話
    await userEvent.click(screen.getByRole('button', { name: '語音輸入' }))
    await waitFor(() => expect(replay).toBeDisabled())
    await userEvent.click(screen.getByRole('button', { name: '結束錄音' }))
    await waitFor(() => expect(replay).toBeEnabled())
    // 重播中不能編輯：編輯會刪掉正在播的訊息，停止鈕跟著消失
    await userEvent.click(replay)
    await within(reply).findByRole('button', { name: '停止播放' })
    for (const edit of screen.queryAllByRole('button', { name: '編輯' })) expect(edit).toBeDisabled()
    endCurrent()
    expect(await within(reply).findByRole('button', { name: '重播' })).toBeEnabled()
  })

  it('pauses with 說話 when the browser recognizer cannot restart itself (#1025)', async () => {
    installRecognition()
    installSynthesis([{ lang: 'zh-TW', name: 'tw' }])
    mockChat()
    renderChat()
    await input()
    await userEvent.click(screen.getByRole('button', { name: '切換到語音對話' }))
    const row = await screen.findByTestId('voice-row')
    const rec = FakeRecognition.last
    const start = FakeRecognition.prototype.start
    FakeRecognition.prototype.start = () => {
      throw new Error('already started')
    }
    act(() => rec!.onend?.())
    FakeRecognition.prototype.start = start
    expect(await within(row).findByRole('button', { name: '說話' })).toBeInTheDocument()
  })

  it('disables replay while a reply is streaming, so an older message cannot cut into it (#1025)', async () => {
    installRecognition()
    installSynthesis([{ lang: 'zh-TW', name: 'tw' }])
    const chat = mockStreamingChat()
    renderChat()
    await userEvent.type(await input(), '第一句')
    await userEvent.click(screen.getByRole('button', { name: '送出' }))
    chat.push(delta('第一則追問'))
    chat.finish()
    const first = (await within(screen.getByRole('log')).findByText('第一則追問')).closest('[data-role="ai"]') as HTMLElement
    expect(await within(first).findByRole('button', { name: '重播' })).toBeEnabled()
    await userEvent.type(screen.getByRole('textbox', { name: '訊息輸入' }), '第二句')
    await userEvent.click(screen.getByRole('button', { name: '送出' }))
    chat.push(delta('第二則'))
    await waitFor(() => expect(within(first).getByRole('button', { name: '重播' })).toBeDisabled())
    chat.finish()
    await waitFor(() => expect(within(first).getByRole('button', { name: '重播' })).toBeEnabled())
  })

  it('sends after a pause, speaks the AI reply, then listens again', async () => {
    installRecognition()
    const { spoken } = installSynthesis([{ lang: 'zh-TW', name: 'tw' }])
    const posted = mockChat('zh-TW', 'AI 的追問')
    renderChat()
    await input()
    await userEvent.click(screen.getByRole('button', { name: '切換到語音對話' }))
    expect(await screen.findByText('聆聽中…請說話')).toBeInTheDocument()
    const first = FakeRecognition.last
    first!.say('我支持拉桿', true)

    await waitFor(() => expect(posted).toEqual([{ content: '我支持拉桿', source: 'speech-browser', language: 'zh-TW' }]))
    await waitFor(() => expect(spoken).toEqual([{ text: 'AI 的追問', lang: 'zh-TW' }]))
    await waitFor(() => expect(FakeRecognition.instances.length).toBeGreaterThan(1))
    expect(await screen.findByText('聆聽中…請說話')).toBeInTheDocument()
  })

  it('does not send an empty utterance and keeps listening', async () => {
    installRecognition()
    installSynthesis([{ lang: 'zh-TW', name: 'tw' }])
    const posted = mockChat()
    renderChat()
    await input()
    await userEvent.click(screen.getByRole('button', { name: '切換到語音對話' }))
    await screen.findByTestId('voice-row')
    await new Promise((r) => setTimeout(r, 80))
    expect(posted).toEqual([])
    expect(screen.getByText('聆聽中…請說話')).toBeInTheDocument()
  })

  it('the auto-send switch off means only the send button submits', async () => {
    installRecognition()
    installSynthesis([{ lang: 'zh-TW', name: 'tw' }])
    const posted = mockChat()
    renderChat()
    await input()
    await userEvent.click(screen.getByRole('button', { name: '切換到語音對話' }))
    await userEvent.click(screen.getByRole('button', { name: '語音設定' }))
    await userEvent.click(await screen.findByRole('switch', { name: '自動送出' }))
    await userEvent.keyboard('{Escape}')
    FakeRecognition.last!.say('不要自動送出', true)
    await new Promise((r) => setTimeout(r, 100))
    expect(posted).toEqual([])
    await userEvent.click(screen.getByRole('button', { name: '立即送出' }))
    await waitFor(() => expect(posted).toEqual([{ content: '不要自動送出', source: 'speech-browser', language: 'zh-TW' }]))
  })

  it('stopping the playback hands the turn to the student', async () => {
    installRecognition()
    const { spoken } = installSynthesis([{ lang: 'zh-TW', name: 'tw' }], { autoEnd: false })
    mockChat()
    renderChat()
    await input()
    await userEvent.click(screen.getByRole('button', { name: '切換到語音對話' }))
    FakeRecognition.last!.say('開始', true)
    await waitFor(() => expect(spoken).toHaveLength(1))
    const before = FakeRecognition.instances.length
    await userEvent.click(await screen.findByRole('button', { name: '停止播放' }))
    await waitFor(() => expect(FakeRecognition.instances.length).toBeGreaterThan(before))
    expect(await screen.findByText('聆聽中…請說話')).toBeInTheDocument()
  })

  it('ending the voice conversation stops listening', async () => {
    installRecognition()
    installSynthesis([{ lang: 'zh-TW', name: 'tw' }])
    mockChat()
    renderChat()
    await input()
    const toggle = screen.getByRole('button', { name: '切換到語音對話' })
    await userEvent.click(toggle)
    expect(await screen.findByRole('button', { name: '切換到文字' })).toBeInTheDocument()
    await userEvent.click(screen.getByRole('button', { name: '切換到文字' }))
    expect(screen.queryByText('聆聽中…請說話')).not.toBeInTheDocument()
    expect(screen.getByRole('button', { name: '切換到語音對話' })).toBeInTheDocument()
  })

  it('announces the voice state to screen readers without writing it on screen', async () => {
    installRecognition()
    installSynthesis([{ lang: 'zh-TW', name: 'tw' }])
    mockChat()
    renderChat()
    await input()
    await userEvent.click(screen.getByRole('button', { name: '切換到語音對話' }))
    const status = await screen.findByText('聆聽中…請說話')
    expect(status).toHaveAttribute('role', 'status')
    expect(status).toHaveClass('sr-only')
    expect(screen.getByTestId('voice-row')).not.toHaveTextContent(/\S/u)
  })
})

describe('microphone problems in the OpenAI fallback (S-05.5)', () => {
  class IdleRecorder {
    static isTypeSupported = () => true
    state: 'inactive' | 'recording' = 'inactive'
    mimeType = 'audio/webm'
    ondataavailable: ((e: { data: Blob }) => void) | null = null
    onstop: (() => void) | null = null
    start() {
      this.state = 'recording'
    }
    stop() {
      this.state = 'inactive'
      this.onstop?.()
    }
  }

  afterEach(() => {
    vi.unstubAllGlobals()
    removeMediaDevices()
  })

  it('does not blame permissions when there is no microphone', async () => {
    mockChat()
    vi.stubGlobal('MediaRecorder', IdleRecorder)
    installMediaDevices({ getUserMedia: () => Promise.reject(new DOMException('x', 'NotFoundError')) })
    renderChat()
    await input()
    await userEvent.click(screen.getByRole('button', { name: '語音輸入' }))
    expect(await screen.findByText(/找不到可用的麥克風/u, { ignore: NOTICE_IGNORE })).toBeInTheDocument()
    expect(screen.queryByText(/允許麥克風權限/u, { ignore: NOTICE_IGNORE })).not.toBeInTheDocument()
  })

  it('tells the student when the microphone is unplugged mid-recording', async () => {
    mockChat()
    vi.stubGlobal('MediaRecorder', IdleRecorder)
    const { tracks } = installMediaDevices()
    renderChat()
    await input()
    await userEvent.click(screen.getByRole('button', { name: '語音輸入' }))
    await waitFor(() => expect(tracks).toHaveLength(1))
    tracks[0]!.unplug()
    expect(await screen.findByText(/找不到可用的麥克風/u, { ignore: NOTICE_IGNORE })).toBeInTheDocument()
    expect(screen.getByRole('button', { name: '語音輸入' })).toBeInTheDocument()
  })
})

describe('speaking the reply while it is generated (S-05.2)', () => {
  const texts = (spoken: { text: string }[]) => spoken.map((s) => s.text)

  async function untilGenerating() {
    installRecognition()
    const synthesis = installSynthesis([{ lang: 'zh-TW', name: 'tw' }], { autoEnd: false })
    const chat = mockStreamingChat()
    renderChat()
    await input()
    await userEvent.click(screen.getByRole('button', { name: '切換到語音對話' }))
    FakeRecognition.last!.say('開始', true)
    await waitFor(() => expect(chat.posted).toHaveLength(1))
    return { ...synthesis, chat }
  }

  it('starts at the first sentence and listens only after the whole reply was spoken', async () => {
    const { chat, spoken, endCurrent } = await untilGenerating()
    chat.push(delta('你為什麼'))
    chat.push(delta('這樣想？如果'))
    await waitFor(() => expect(texts(spoken)).toEqual(['你為什麼這樣想？']))
    const recognizers = FakeRecognition.instances.length

    endCurrent()
    await new Promise((r) => setTimeout(r, 20))
    expect(FakeRecognition.instances).toHaveLength(recognizers)

    chat.push(delta('換成別人呢？'))
    chat.finish()
    await waitFor(() => expect(texts(spoken)).toEqual(['你為什麼這樣想？', '如果換成別人呢？']))
    expect(FakeRecognition.instances).toHaveLength(recognizers)

    endCurrent()
    await waitFor(() => expect(FakeRecognition.instances.length).toBeGreaterThan(recognizers))
    expect(await screen.findByText('聆聽中…請說話')).toBeInTheDocument()
  })

  it('keeps showing the waiting state until a whole sentence is ready', async () => {
    const { chat, spoken } = await untilGenerating()
    chat.push(delta('還沒講完的'))
    expect(await screen.findByText('還沒講完的')).toBeInTheDocument()
    expect(spoken).toEqual([])
    expect(screen.queryByRole('button', { name: '停止播放' })).not.toBeInTheDocument()
  })

  it('stopping mid-generation drops the rest and hands the turn over at once', async () => {
    const { chat, spoken } = await untilGenerating()
    chat.push(delta('第一句。第二句。第'))
    await waitFor(() => expect(texts(spoken)).toEqual(['第一句。']))
    await userEvent.click(screen.getByRole('button', { name: '停止播放' }))
    expect(await screen.findByText('聆聽中…請說話')).toBeInTheDocument()

    chat.push(delta('三句。'))
    chat.finish()
    expect(await within(screen.getByRole('log')).findByText(/第三句/u)).toBeVisible() // 文字照常顯示
    await new Promise((r) => setTimeout(r, 20))
    expect(texts(spoken)).toEqual(['第一句。'])
  })

  it('replays the whole reply after it was interrupted', async () => {
    const { chat, spoken } = await untilGenerating()
    chat.push(delta('第一句。第二句。'))
    await waitFor(() => expect(spoken).toHaveLength(1))
    await userEvent.click(screen.getByRole('button', { name: '停止播放' }))
    chat.finish()
    await userEvent.click(await screen.findByRole('button', { name: '重播' }))
    await waitFor(() => expect(texts(spoken)).toEqual(['第一句。', '第一句。第二句。']))
  })

  it('holds the next message until the interrupted reply has finished generating', async () => {
    const { chat, spoken, endCurrent } = await untilGenerating()
    chat.push(delta('第一句。第二句。第'))
    await waitFor(() => expect(spoken).toHaveLength(1))
    await userEvent.click(screen.getByRole('button', { name: '停止播放' }))
    await screen.findByText('聆聽中…請說話')

    FakeRecognition.last!.say('等等我有問題', true)
    // 自動送出開著：停頓後自己送出（測試把停頓與倒數縮成 30ms），不需要也沒有「立即送出」
    await new Promise((r) => setTimeout(r, 20))
    expect(chat.posted).toHaveLength(1)

    chat.push(delta('三句。'))
    chat.finish()
    await waitFor(() => expect(chat.posted).toHaveLength(2))
    expect(chat.posted[1]!.content).toBe('等等我有問題')

    chat.push(delta('新的回覆。'))
    chat.finish()
    await waitFor(() => expect(texts(spoken)).toEqual(['第一句。', '新的回覆。']))
    endCurrent()
    expect(await screen.findByText('聆聽中…請說話')).toBeInTheDocument()
  })

  it('stops and does not take the turn when the reply fails midway', async () => {
    const { chat, spoken, synth } = await untilGenerating()
    chat.push(delta('第一句。第二句。第'))
    await waitFor(() => expect(spoken).toHaveLength(1))
    const recognizers = FakeRecognition.instances.length
    chat.fail()
    await waitFor(() => expect(synth.cancel).toHaveBeenCalled())
    await new Promise((r) => setTimeout(r, 20))
    expect(texts(spoken)).toEqual(['第一句。'])
    expect(FakeRecognition.instances).toHaveLength(recognizers)
    expect(screen.queryByRole('button', { name: '停止播放' })).not.toBeInTheDocument()
  })

  it('keeps the playback failure visible while it listens, and offers replay once the reply is done', async () => {
    installRecognition()
    installSynthesis([])
    server.use(http.post('/api/voice/speech', () => apiError(429, 'ai_usage_exceeded')))
    const chat = mockStreamingChat()
    renderChat()
    await input()
    await userEvent.click(screen.getByRole('button', { name: '切換到語音對話' }))
    FakeRecognition.last!.say('開始', true)
    await waitFor(() => expect(chat.posted).toHaveLength(1))
    chat.push(delta('第一句。第二句。第'))

    expect(await screen.findByText(/無法播放蘇格拉底的語音/u, { ignore: NOTICE_IGNORE })).toBeInTheDocument()
    expect(await screen.findByText('聆聽中…請說話')).toBeInTheDocument()
    expect(screen.getByText(/無法播放蘇格拉底的語音/u, { ignore: NOTICE_IGNORE })).toBeInTheDocument()

    chat.push(delta('三句。'))
    chat.finish()
    expect(await screen.findByRole('button', { name: '重播' })).toBeInTheDocument()
    FakeRecognition.last!.say('我先說', false)
    expect(screen.getByText(/無法播放蘇格拉底的語音/u, { ignore: NOTICE_IGNORE })).toBeInTheDocument()
  })

  it('does not let the idle hint replace the playback failure', async () => {
    const timeouts = vi.spyOn(window, 'setTimeout')
    installRecognition()
    installSynthesis([])
    server.use(http.post('/api/voice/speech', () => new HttpResponse(null, { status: 502 })))
    const chat = mockStreamingChat()
    renderChat()
    await input()
    await userEvent.click(screen.getByRole('button', { name: '切換到語音對話' }))
    FakeRecognition.last!.say('開始', true)
    await waitFor(() => expect(chat.posted).toHaveLength(1))
    chat.push(delta('第一句。第'))
    await screen.findByText(/無法播放蘇格拉底的語音/u, { ignore: NOTICE_IGNORE })
    await screen.findByText('聆聽中…請說話')
    const hint = timeouts.mock.calls.findLast(([, ms]) => ms === 30_000)?.[0] as () => void
    act(() => hint())
    expect(screen.getByText(/無法播放蘇格拉底的語音/u, { ignore: NOTICE_IGNORE })).toBeInTheDocument()
    timeouts.mockRestore()
  })

  it('clears the playback failure once the next reply can be spoken', async () => {
    installRecognition()
    const { spoken, synth, endCurrent } = installSynthesis([], { autoEnd: false })
    server.use(http.post('/api/voice/speech', () => new HttpResponse(null, { status: 502 })))
    const chat = mockStreamingChat()
    renderChat()
    await input()
    await userEvent.click(screen.getByRole('button', { name: '切換到語音對話' }))
    FakeRecognition.last!.say('開始', true)
    await waitFor(() => expect(chat.posted).toHaveLength(1))
    chat.push(delta('第一句。第'))
    await screen.findByText(/無法播放蘇格拉底的語音/u, { ignore: NOTICE_IGNORE })
    chat.push(delta('二句。'))
    chat.finish()
    await screen.findByRole('button', { name: '重播' })

    synth.getVoices = () => [{ lang: 'zh-TW', name: 'tw' }]
    await userEvent.click(screen.getByRole('button', { name: '重播' }))
    await waitFor(() => expect(spoken).toHaveLength(1))
    expect(screen.queryByText(/無法播放蘇格拉底的語音/u, { ignore: NOTICE_IGNORE })).not.toBeInTheDocument()
    endCurrent()
    await screen.findByText('聆聽中…請說話')
  })

  it('keeps the queued message through a failed reply and sends it after the retry succeeds', async () => {
    const { chat, spoken } = await untilGenerating()
    server.use(http.post('/api/conversations/c1/stream', () => sse(delta('重試的回覆。'), done)))
    chat.push(delta('第一句。第二句。第'))
    await waitFor(() => expect(spoken).toHaveLength(1))
    await userEvent.click(screen.getByRole('button', { name: '停止播放' }))
    await screen.findByText('聆聽中…請說話')
    FakeRecognition.last!.say('等等我有問題', true)
    // 自動送出開著：停頓後自己送出（測試把停頓與倒數縮成 30ms），不需要也沒有「立即送出」

    chat.fail()
    expect(await screen.findByText(/重試成功後.*自動送出/u, { ignore: NOTICE_IGNORE })).toBeInTheDocument()
    await new Promise((r) => setTimeout(r, 20))
    expect(chat.posted).toHaveLength(1)

    await userEvent.click(await screen.findByRole('button', { name: '重試' }))
    await waitFor(() => expect(chat.posted).toHaveLength(2))
    expect(chat.posted[1]!.content).toBe('等等我有問題')
    expect(screen.queryByText(/重試成功後.*自動送出/u, { ignore: NOTICE_IGNORE })).not.toBeInTheDocument()
    expect(spoken).toHaveLength(1)
  })

  it('keeps waiting when the retry fails too', async () => {
    const { chat, spoken } = await untilGenerating()
    server.use(http.post('/api/conversations/c1/stream', () => sse('event: error\ndata: {"code":"ai_unavailable"}\n\n')))
    chat.push(delta('第一句。第'))
    await waitFor(() => expect(spoken).toHaveLength(1))
    await userEvent.click(screen.getByRole('button', { name: '停止播放' }))
    await screen.findByText('聆聽中…請說話')
    FakeRecognition.last!.say('我的問題', true)
    // 自動送出開著：停頓後自己送出（測試把停頓與倒數縮成 30ms），不需要也沒有「立即送出」
    chat.fail()
    await userEvent.click(await screen.findByRole('button', { name: '重試' }))
    expect(await screen.findByText(/重試成功後.*自動送出/u, { ignore: NOTICE_IGNORE })).toBeInTheDocument()
    expect(chat.posted).toHaveLength(1)
  })

  it('does not send past a failed reply when the student finishes talking after it failed', async () => {
    const { chat, spoken } = await untilGenerating()
    server.use(http.post('/api/conversations/c1/stream', () => sse(delta('重試的回覆。'), done)))
    chat.push(delta('第一句。第'))
    await waitFor(() => expect(spoken).toHaveLength(1))
    await userEvent.click(screen.getByRole('button', { name: '停止播放' }))
    await screen.findByText('聆聽中…請說話')
    chat.fail()
    await screen.findByRole('button', { name: '重試' })

    FakeRecognition.last!.say('失敗之後才說完', true)
    // 自動送出開著：停頓後自己送出（測試把停頓與倒數縮成 30ms），不需要也沒有「立即送出」
    expect(await screen.findByText(/重試成功後.*自動送出/u, { ignore: NOTICE_IGNORE })).toBeInTheDocument()
    expect(chat.posted).toHaveLength(1)

    await userEvent.click(screen.getByRole('button', { name: '重試' }))
    await waitFor(() => expect(chat.posted).toHaveLength(2))
    expect(chat.posted[1]!.content).toBe('失敗之後才說完')
  })

  it('leaving the voice conversation cancels the queued message but keeps the text', async () => {
    const { chat, spoken } = await untilGenerating()
    chat.push(delta('第一句。第'))
    await waitFor(() => expect(spoken).toHaveLength(1))
    await userEvent.click(screen.getByRole('button', { name: '停止播放' }))
    await screen.findByText('聆聽中…請說話')
    FakeRecognition.last!.say('先留著', true)
    // 自動送出開著：停頓後自己送出（測試把停頓與倒數縮成 30ms），不需要也沒有「立即送出」
    await userEvent.click(screen.getByRole('button', { name: '切換到文字' }))
    chat.finish()
    await new Promise((r) => setTimeout(r, 20))
    expect(chat.posted).toHaveLength(1)
    expect(screen.getByRole('textbox', { name: '訊息輸入' })).toHaveValue('先留著')
  })

  it('reads the retried reply from the start after a midway failure', async () => {
    const { chat, spoken, endCurrent } = await untilGenerating()
    server.use(http.post('/api/conversations/c1/stream', () => sse(delta('重新回覆。'), done)))
    chat.push(delta('第一句。第二句。第'))
    await waitFor(() => expect(spoken).toHaveLength(1))
    chat.fail()
    await userEvent.click(await screen.findByRole('button', { name: '重試' }))
    await waitFor(() => expect(texts(spoken)).toEqual(['第一句。', '重新回覆。']))
    endCurrent()
    expect(await screen.findByText('聆聽中…請說話')).toBeInTheDocument()
  })

  it('does not read out a reply that was already generating when the conversation started', async () => {
    installRecognition()
    const { spoken } = installSynthesis([{ lang: 'zh-TW', name: 'tw' }])
    const chat = mockStreamingChat()
    renderChat()
    await userEvent.type(await input(), '打字發問')
    await userEvent.click(screen.getByRole('button', { name: '送出' }))
    await waitFor(() => expect(chat.posted).toHaveLength(1))
    chat.push(delta('第一句。第'))
    await screen.findByText(/第一句/u)
    await userEvent.click(screen.getByRole('button', { name: '切換到語音對話' }))
    FakeRecognition.last!.say('插話', true)
    // 自動送出開著：停頓後自己送出（測試把停頓與倒數縮成 30ms），不需要也沒有「立即送出」
    chat.push(delta('二句。'))
    chat.finish()
    await waitFor(() => expect(chat.posted).toHaveLength(2))
    expect(spoken).toEqual([])
  })
})

describe('barge-in during AI playback (S-05.5)', () => {
  beforeEach(() => {
    installAudioGraph()
    installRecognition()
    vi.spyOn(console, 'warn').mockImplementation(() => {})
  })
  afterEach(() => {
    vi.restoreAllMocks()
    vi.unstubAllGlobals()
    removeMediaDevices()
  })

  async function untilSpeaking() {
    const synthesis = installSynthesis([{ lang: 'zh-TW', name: 'tw' }], { autoEnd: false })
    mockChat()
    const view = renderChat()
    await input()
    await userEvent.click(screen.getByRole('button', { name: '切換到語音對話' }))
    FakeRecognition.last!.say('開始', true)
    await waitFor(() => expect(synthesis.spoken).toHaveLength(1))
    return { ...synthesis, view }
  }

  function studentSpeaks() {
    const emit = (s: Float32Array) => FakeWorkletNode.last!.emit(s)
    feed(noiseSource(48_000, -60), 1200, emit)
    feed(voicedSource(48_000, -20), 600, emit)
  }

  it('keeps capturing while the AI speaks, without running the recognizer', async () => {
    const { tracks } = installMediaDevices()
    await untilSpeaking()
    const recognizers = FakeRecognition.instances.length
    await waitFor(() => expect(FakeWorkletNode.instances).toHaveLength(1))
    expect(tracks[0]!.readyState).toBe('live')
    expect(FakeRecognition.instances).toHaveLength(recognizers)
  })

  it('speaking stops the playback, frees the microphone, and hands the turn over', async () => {
    const { tracks } = installMediaDevices()
    const { synth } = await untilSpeaking()
    await waitFor(() => expect(FakeWorkletNode.instances).toHaveLength(1))
    const recognizers = FakeRecognition.instances.length
    studentSpeaks()
    expect(synth.cancel).toHaveBeenCalled()
    expect(tracks[0]!.readyState).toBe('ended')
    await waitFor(() => expect(FakeRecognition.instances.length).toBeGreaterThan(recognizers))
    expect(await screen.findByText('聆聽中…請說話')).toBeInTheDocument()
  })

  it('asks the student to say it again after speaking interrupted the AI', async () => {
    installMediaDevices()
    await untilSpeaking()
    await waitFor(() => expect(FakeWorkletNode.instances).toHaveLength(1))
    studentSpeaks()
    expect(await screen.findByText(/請再說一次/u, { ignore: NOTICE_IGNORE })).toBeInTheDocument()
    await waitFor(() => expect(screen.getByText('聆聽中…請說話')).toBeInTheDocument())
    FakeRecognition.last!.say('我是說', false)
    await waitFor(() => expect(screen.queryByText(/請再說一次/u, { ignore: NOTICE_IGNORE })).not.toBeInTheDocument())
  })

  it('keeps one microphone open across the sentences of a streamed reply', async () => {
    const { getUserMedia } = installMediaDevices()
    const { spoken, endCurrent } = installSynthesis([{ lang: 'zh-TW', name: 'tw' }], { autoEnd: false })
    const chat = mockStreamingChat()
    renderChat()
    await input()
    await userEvent.click(screen.getByRole('button', { name: '切換到語音對話' }))
    FakeRecognition.last!.say('開始', true)
    await waitFor(() => expect(chat.posted).toHaveLength(1))
    chat.push(delta('第一句。第二句。第三句'))
    await waitFor(() => expect(FakeWorkletNode.instances).toHaveLength(1))
    endCurrent()
    await waitFor(() => expect(spoken).toHaveLength(2))
    await new Promise((r) => setTimeout(r, 20))
    expect(getUserMedia).toHaveBeenCalledTimes(1)
    expect(FakeWorkletNode.instances).toHaveLength(1)
  })

  it('interrupts between sentences while the reply is still generating', async () => {
    installMediaDevices()
    const { spoken, endCurrent } = installSynthesis([{ lang: 'zh-TW', name: 'tw' }], { autoEnd: false })
    const chat = mockStreamingChat()
    renderChat()
    await input()
    await userEvent.click(screen.getByRole('button', { name: '切換到語音對話' }))
    FakeRecognition.last!.say('開始', true)
    await waitFor(() => expect(chat.posted).toHaveLength(1))
    chat.push(delta('第一句。第'))
    await waitFor(() => expect(FakeWorkletNode.instances).toHaveLength(1))
    endCurrent()
    await new Promise((r) => setTimeout(r, 10))
    studentSpeaks()
    expect(await screen.findByText(/請再說一次/u, { ignore: NOTICE_IGNORE })).toBeInTheDocument()
    chat.push(delta('二句。'))
    chat.finish()
    await new Promise((r) => setTimeout(r, 20))
    expect(spoken).toHaveLength(1)
  })

  it('keeps playing and offers the button when the microphone is denied', async () => {
    installMediaDevices({ getUserMedia: () => Promise.reject(new DOMException('x', 'NotAllowedError')) })
    await untilSpeaking()
    await userEvent.click(screen.getByRole('button', { name: '語音設定' }))
    // 每列是圖示｜名稱｜狀態，出問題時說明直接寫在列下方
    const panel = await screen.findByTestId('voice-audio-diagnostics')
    expect(await within(panel).findByRole('button', { name: /開口偵測: 無法使用/u })).toBeInTheDocument()
    expect(screen.getByText('蘇格拉底正在說話…')).toBeInTheDocument()
    expect(screen.getByRole('button', { name: '停止播放' })).toBeInTheDocument()
    expect(screen.queryByText(/無法使用麥克風/u, { ignore: NOTICE_IGNORE })).not.toBeInTheDocument()
  })

  it('shows what the browser reported, and warns that speechSynthesis is high risk', async () => {
    installMediaDevices({
      supported: { echoCancellation: true },
      settings: { echoCancellation: true },
    })
    await untilSpeaking()
    await userEvent.click(screen.getByRole('button', { name: '語音設定' }))
    const panel = await screen.findByTestId('voice-audio-diagnostics')
    // 狀態是圖示，名稱與狀態在圖示鈕的可及名稱裡（滑過、聚焦或點一下顯示）
    expect(await within(panel).findByRole('button', { name: 'AEC: 已開啟（瀏覽器回報）' })).toBeInTheDocument()
    expect(within(panel).getByRole('button', { name: 'NS: 不支援' })).toBeInTheDocument()
    expect(panel).toHaveTextContent(/建議戴耳機/u)
  })

  it('still releases everything when the voice conversation ends during playback', async () => {
    const { tracks } = installMediaDevices()
    await untilSpeaking()
    await waitFor(() => expect(FakeWorkletNode.instances).toHaveLength(1))
    await userEvent.click(screen.getByRole('button', { name: '切換到文字' }))
    expect(tracks[0]!.readyState).toBe('ended')
    expect(FakeWorkletNode.last!.disconnect).toHaveBeenCalled()
    expect(FakeAudioContext.last!.close).toHaveBeenCalled()
  })

  it('releases everything when the page goes away during playback', async () => {
    const { tracks } = installMediaDevices()
    const { view } = await untilSpeaking()
    await waitFor(() => expect(FakeWorkletNode.instances).toHaveLength(1))
    const recognizers = FakeRecognition.instances.length
    view.unmount()
    expect(tracks[0]!.readyState).toBe('ended')
    expect(FakeAudioContext.last!.close).toHaveBeenCalled()
    await new Promise((r) => setTimeout(r, 20))
    expect(FakeRecognition.instances).toHaveLength(recognizers)
  })

  it('releases the audio context when the voice conversation cannot start', async () => {
    installMediaDevices()
    mockChat()
    renderChat()
    await input()
    await userEvent.click(screen.getByRole('button', { name: '切換到語音對話' }))
    FakeRecognition.last!.fail('not-allowed')
    expect(await screen.findByText(/無法使用麥克風/u, { ignore: NOTICE_IGNORE })).toBeInTheDocument()
    expect(FakeAudioContext.last!.close).toHaveBeenCalled()
  })

  it('the manual button still interrupts while detection is running', async () => {
    const { tracks } = installMediaDevices()
    await untilSpeaking()
    await waitFor(() => expect(FakeWorkletNode.instances).toHaveLength(1))
    await userEvent.click(screen.getByRole('button', { name: '停止播放' }))
    expect(await screen.findByText('聆聽中…請說話')).toBeInTheDocument()
    expect(tracks[0]!.readyState).toBe('ended')
    expect(screen.queryByText(/請再說一次/u, { ignore: NOTICE_IGNORE })).not.toBeInTheDocument()
  })
})
