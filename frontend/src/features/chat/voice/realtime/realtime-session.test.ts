import { afterEach, beforeEach, describe, expect, it, vi, type Mock, type Mocked } from 'vitest'
import { MicrophoneError, openMicrophone } from '@/features/chat/voice/audio/microphone'
import { startFrameCapture } from '@/features/chat/voice/audio/frame-capture'
import { decodePcm16, encodePcm16 } from '@/features/chat/voice/realtime/pcm'
import { createRealtimeSession, realtimeUrl, type RealtimeCallbacks } from '@/features/chat/voice/realtime/realtime-session'

vi.mock('@/features/chat/voice/audio/microphone', async (original) => ({
  ...(await original<typeof import('@/features/chat/voice/audio/microphone')>()),
  openMicrophone: vi.fn(),
}))
vi.mock('@/features/chat/voice/audio/frame-capture', async (original) => ({
  ...(await original<typeof import('@/features/chat/voice/audio/frame-capture')>()),
  startFrameCapture: vi.fn(),
}))

class FakeSocket {
  static last: FakeSocket
  static OPEN = 1
  readyState = 0
  sent: Record<string, unknown>[] = []
  onopen: (() => void) | null = null
  onclose: (() => void) | null = null
  onerror: (() => void) | null = null
  onmessage: ((e: { data: string }) => void) | null = null
  url: string
  constructor(url: string) {
    this.url = url
    FakeSocket.last = this
  }
  send(data: string) {
    this.sent.push(JSON.parse(data) as Record<string, unknown>)
  }
  close = vi.fn(() => {
    this.readyState = 3
  })
  open() {
    this.readyState = 1
    this.onopen?.()
  }
  event(body: Record<string, unknown>) {
    this.onmessage?.({ data: JSON.stringify(body) })
  }
  drop() {
    this.readyState = 3
    this.onclose?.()
  }
  ofType(type: string) {
    return this.sent.filter((e) => e.type === type)
  }
}

type Source = { onended: (() => void) | null; stop: ReturnType<typeof vi.fn> }

function fakeAudioContext() {
  const sources: Source[] = []
  const instances: { close: ReturnType<typeof vi.fn>; sources: Source[]; sampleRate: number }[] = []
  class Ctx {
    currentTime = 0
    sampleRate = 48_000
    destination = {}
    sources = sources
    resume = vi.fn(() => Promise.resolve())
    close = vi.fn(() => Promise.resolve())
    constructor() {
      instances.push(this)
    }
    createBuffer(_c: number, length: number, rate: number) {
      return { duration: length / rate, copyToChannel: vi.fn() }
    }
    createBufferSource() {
      const source = { buffer: null, onended: null, connect: vi.fn(), disconnect: vi.fn(), start: vi.fn(), stop: vi.fn() }
      sources.push(source)
      return source
    }
  }
  return { Ctx, instances, sources }
}

const audioDelta = (responseId: string, ms = 40) => ({
  type: 'response.output_audio.delta',
  response_id: responseId,
  item_id: responseId.replace('resp', 'item'),
  delta: encodePcm16(new Int16Array((24_000 * ms) / 1000)),
})
const created = (id: string) => ({ type: 'response.created', response: { id, status: 'in_progress' } })
const done = (id: string, status = 'completed') => ({ type: 'response.done', response: { id, status } })

function callbacks(): Mocked<RealtimeCallbacks> {
  return {
    onNotice: vi.fn<RealtimeCallbacks['onNotice']>(),
    onPhase: vi.fn<RealtimeCallbacks['onPhase']>(),
    onMicrophone: vi.fn<RealtimeCallbacks['onMicrophone']>(),
    onTranscript: vi.fn<RealtimeCallbacks['onTranscript']>(),
    onReplyDelta: vi.fn<RealtimeCallbacks['onReplyDelta']>(),
    onReplyEnd: vi.fn<RealtimeCallbacks['onReplyEnd']>(),
    onReplyFailed: vi.fn<RealtimeCallbacks['onReplyFailed']>(),
    onSettled: vi.fn<RealtimeCallbacks['onSettled']>(),
    onClosed: vi.fn<RealtimeCallbacks['onClosed']>(),
  }
}

describe('realtime session', () => {
  let audio: ReturnType<typeof fakeAudioContext>
  let cb: ReturnType<typeof callbacks>
  let frame: (samples: Float32Array) => void
  let micClose: Mock<() => void>
  let captureStop: Mock<() => void>
  let micEvents: { onEnded?: () => void; onMuted?: () => void }

  const flush = async () => {
    for (let i = 0; i < 5; i += 1) await Promise.resolve()
  }
  async function connected(interruptible = true) {
    const session = createRealtimeSession('conv1', 'zh-TW', cb, interruptible)
    await flush()
    FakeSocket.last.open()
    await flush()
    FakeSocket.last.event({ type: 'sglang.input_audio.accepted', seq: 0 })
    return session
  }
  const sendFrame = () => frame(new Float32Array(4800).fill(0.5))

  beforeEach(() => {
    vi.useFakeTimers()
    audio = fakeAudioContext()
    cb = callbacks()
    micClose = vi.fn<() => void>()
    captureStop = vi.fn<() => void>()
    micEvents = {}
    vi.stubGlobal('AudioContext', audio.Ctx)
    vi.stubGlobal('WebSocket', FakeSocket)
    vi.mocked(openMicrophone).mockImplementation((opts) => {
      micEvents = opts ?? {}
      return Promise.resolve({
        stream: {} as MediaStream,
        diagnostics: { features: {} } as never,
        close: micClose,
      })
    })
    vi.mocked(startFrameCapture).mockImplementation((_ctx, _stream, opts) => {
      frame = (samples) => opts.onFrame({ samples, sampleRate: 48_000 })
      return Promise.resolve({ stop: captureStop })
    })
  })

  afterEach(() => {
    vi.useRealTimers()
    vi.unstubAllGlobals()
    vi.clearAllMocks()
  })

  it('builds a same-origin websocket url', () => {
    expect(realtimeUrl('c1', 'en', { protocol: 'https:', host: 'a.example' })).toBe('wss://a.example/api/conversations/c1/voice?language=en')
    expect(realtimeUrl('c1', 'zh-TW', { protocol: 'http:', host: 'localhost:5173' })).toBe('ws://localhost:5173/api/conversations/c1/voice?language=zh-TW')
  })

  it('reports listening only after the server answered', async () => {
    const session = createRealtimeSession('conv1', 'zh-TW', cb, true)
    await flush()
    expect(cb.onPhase).toHaveBeenLastCalledWith('connecting')
    FakeSocket.last.open()
    await flush()
    expect(cb.onPhase).not.toHaveBeenCalledWith('listening')
    FakeSocket.last.event({ type: 'sglang.input_audio.accepted', seq: 0 })
    expect(cb.onPhase).toHaveBeenLastCalledWith('listening')
    session.close()
  })

  it('sends 16 kHz audio with contiguous seq and an event id', async () => {
    const session = await connected()
    sendFrame()
    sendFrame()
    const appends = FakeSocket.last.ofType('input_audio_buffer.append')
    expect(appends.map((e) => (e.sglang as { seq: number }).seq)).toEqual([0, 1])
    expect(appends[0]!.event_id).toEqual(expect.any(String))
    expect(appends[0]!.event_id).not.toBe(appends[1]!.event_id)
    expect(decodePcm16(appends[0]!.audio as string).length).toBe(1600)
    session.close()
  })

  it('does not send audio before the socket is open', async () => {
    const session = createRealtimeSession('conv1', 'zh-TW', cb, true)
    await flush()
    expect(startFrameCapture).not.toHaveBeenCalled()
    session.close()
  })

  it('interrupts the open reply and asks the server to cancel it when the next utterance arrives', async () => {
    const session = await connected()
    const ws = FakeSocket.last
    const transcript = (text: string) => ws.event({ type: 'conversation.item.input_audio_transcription.completed', transcript: text })
    transcript('甲')
    ws.event(created('resp_1'))
    ws.event({ type: 'response.output_text.delta', response_id: 'resp_1', delta: '第一次' })
    expect(cb.onReplyEnd).not.toHaveBeenCalled()

    transcript('乙')
    expect(ws.ofType('response.cancel')).toHaveLength(1)
    expect(cb.onReplyEnd).toHaveBeenCalledTimes(1)
    expect(cb.onTranscript).toHaveBeenLastCalledWith('乙')
    expect(cb.onReplyEnd.mock.invocationCallOrder[0]).toBeLessThan(cb.onTranscript.mock.invocationCallOrder[1]!)

    ws.event({ type: 'response.output_text.delta', response_id: 'resp_1', delta: '遲到' })
    ws.event(done('resp_1', 'cancelled'))
    ws.event(created('resp_2'))
    ws.event({ type: 'response.output_text.delta', response_id: 'resp_2', delta: '第二次' })
    expect(cb.onReplyDelta.mock.calls.map((c) => c[0])).toEqual(['第一次', '第二次'])
    session.close()
  })

  it('walks through a whole turn', async () => {
    const session = await connected()
    const ws = FakeSocket.last
    ws.event({ type: 'input_audio_buffer.speech_stopped' })
    expect(cb.onPhase).toHaveBeenLastCalledWith('transcribing')
    ws.event({ type: 'conversation.item.input_audio_transcription.completed', transcript: ' 合成的發言 ' })
    expect(cb.onTranscript).toHaveBeenCalledWith('合成的發言')
    ws.event(created('resp_1'))
    expect(cb.onPhase).toHaveBeenLastCalledWith('waiting')
    ws.event({ type: 'response.output_text.delta', response_id: 'resp_1', delta: '你' })
    expect(cb.onReplyDelta).toHaveBeenCalledWith('你')
    ws.event(audioDelta('resp_1'))
    expect(cb.onPhase).toHaveBeenLastCalledWith('speaking')
    ws.event(done('resp_1'))
    expect(cb.onReplyEnd).toHaveBeenCalledTimes(1)
    expect(cb.onPhase).toHaveBeenLastCalledWith('speaking')
    expect(cb.onSettled).not.toHaveBeenCalled()
    audio.sources[0]!.onended?.()
    expect(cb.onPhase).toHaveBeenLastCalledWith('listening')
    expect(cb.onSettled).toHaveBeenCalledTimes(1)
    session.close()
  })

  it('settles a reply that had no audio', async () => {
    const session = await connected()
    FakeSocket.last.event(created('resp_1'))
    FakeSocket.last.event(done('resp_1'))
    expect(cb.onPhase).toHaveBeenLastCalledWith('listening')
    expect(cb.onSettled).toHaveBeenCalledTimes(1)
    session.close()
  })

  it('on barge-in stops playback at once, reports what was heard and drops late audio', async () => {
    const session = await connected()
    const ws = FakeSocket.last
    ws.event(created('resp_1'))
    ws.event(audioDelta('resp_1'))
    ws.event(audioDelta('resp_1'))
    ws.event({ type: 'input_audio_buffer.speech_started' })
    expect(audio.sources[0]!.stop).toHaveBeenCalled()
    expect(audio.sources[1]!.stop).toHaveBeenCalled()
    expect(cb.onReplyEnd).toHaveBeenCalledTimes(1)
    expect(cb.onPhase).toHaveBeenLastCalledWith('listening')
    const [truncate] = ws.ofType('conversation.item.truncate')
    expect(truncate).toMatchObject({ item_id: 'item_1', content_index: 0, audio_end_ms: 0 })
    expect(truncate!.event_id).toEqual(expect.any(String))
    ws.event(audioDelta('resp_1'))
    ws.event({ type: 'response.output_text.delta', response_id: 'resp_1', delta: '遲到' })
    expect(audio.sources).toHaveLength(2)
    expect(cb.onReplyDelta).not.toHaveBeenCalled()
    ws.event(done('resp_1', 'cancelled'))
    expect(cb.onReplyEnd).toHaveBeenCalledTimes(1)
    expect(cb.onSettled).toHaveBeenCalledTimes(1)
    session.close()
  })

  it('reports only the current reply when a later reply is interrupted', async () => {
    const session = await connected()
    const ws = FakeSocket.last
    const ctx = audio.instances[0] as unknown as { currentTime: number }
    for (const id of ['resp_1', 'resp_2']) {
      ws.event(created(id))
      ws.event(audioDelta(id, 1000))
      ws.event(done(id))
      ctx.currentTime += 2
      audio.sources.at(-1)?.onended?.()
    }
    ws.event(created('resp_3'))
    ws.event(audioDelta('resp_3', 1000))
    ctx.currentTime += 0.3
    ws.event({ type: 'input_audio_buffer.speech_started' })
    const [truncate] = ws.ofType('conversation.item.truncate')
    expect(truncate!.audio_end_ms).toBeLessThan(500)
    session.close()
  })

  it('ends the session when the server says the turn failed', async () => {
    await connected()
    const ws = FakeSocket.last
    ws.event(created('resp_1'))
    ws.event({ type: 'response.output_text.delta', response_id: 'resp_1', delta: '你' })
    ws.event({ type: 'socrates.turn.failed' })
    expect(cb.onReplyFailed).toHaveBeenCalledTimes(1)
    expect(cb.onClosed).toHaveBeenCalledWith('replyFailed')
    expect(micClose).toHaveBeenCalled()
    expect(cb.onReplyFailed.mock.invocationCallOrder[0]).toBeLessThan(cb.onReplyEnd.mock.invocationCallOrder[0]!)
  })

  it('closes with classroomUnavailable when the failed notice carries the classroom code', async () => {
    await connected()
    const ws = FakeSocket.last
    ws.event(created('resp_1'))
    ws.event({ type: 'socrates.turn.failed', code: 'classroom_ai_unavailable' })
    expect(cb.onReplyFailed).toHaveBeenCalledTimes(1)
    expect(cb.onClosed).toHaveBeenCalledWith('classroomUnavailable')
    expect(micClose).toHaveBeenCalled()
  })

  it('treats an unknown failed-notice code like a plain failed turn', async () => {
    await connected()
    const ws = FakeSocket.last
    ws.event(created('resp_1'))
    ws.event({ type: 'socrates.turn.failed', code: 'something_else' })
    expect(cb.onClosed).toHaveBeenCalledWith('replyFailed')
  })

  it('fails only the turn, not the session, when a transcript gets no reply within 10 seconds', async () => {
    const session = await connected()
    const ws = FakeSocket.last
    ws.event({ type: 'conversation.item.input_audio_transcription.completed', transcript: '合成的發言' })
    vi.advanceTimersByTime(9_999)
    expect(cb.onReplyFailed).not.toHaveBeenCalled()
    vi.advanceTimersByTime(1)
    expect(cb.onReplyFailed).toHaveBeenCalledTimes(1)
    expect(cb.onNotice).toHaveBeenCalledWith('turnFailed')
    expect(cb.onPhase).toHaveBeenLastCalledWith('listening')
    expect(ws.ofType('response.cancel')).toHaveLength(1)
    // 會話、麥克風、連線都照舊
    expect(cb.onClosed).not.toHaveBeenCalled()
    expect(micClose).not.toHaveBeenCalled()
    sendFrame()
    expect(ws.ofType('input_audio_buffer.append')).toHaveLength(1)
    session.close()
  })

  it('does not time out the reply while the student keeps talking, and counts again from when they stop', async () => {
    const session = await connected()
    const ws = FakeSocket.last
    ws.event({ type: 'conversation.item.input_audio_transcription.completed', transcript: '第一句' })
    vi.advanceTimersByTime(4_000)
    // 學生接著講：伺服器要等他說完才開回覆，講多久都不算回覆逾時
    ws.event({ type: 'input_audio_buffer.speech_started' })
    vi.advanceTimersByTime(60_000)
    expect(cb.onReplyFailed).not.toHaveBeenCalled()
    expect(ws.ofType('response.cancel')).toHaveLength(0)

    ws.event({ type: 'input_audio_buffer.speech_stopped' })
    vi.advanceTimersByTime(9_999)
    expect(cb.onReplyFailed).not.toHaveBeenCalled()
    vi.advanceTimersByTime(1)
    expect(cb.onReplyFailed).toHaveBeenCalledTimes(1)
    expect(cb.onNotice).toHaveBeenCalledWith('turnFailed')
    session.close()
  })

  it('still delivers the reply that comes after the student kept talking past 10 seconds', async () => {
    const session = await connected()
    const ws = FakeSocket.last
    const transcript = (text: string) => ws.event({ type: 'conversation.item.input_audio_transcription.completed', transcript: text })
    transcript('第一句')
    ws.event({ type: 'input_audio_buffer.speech_started' })
    vi.advanceTimersByTime(30_000)
    ws.event({ type: 'input_audio_buffer.speech_stopped' })
    transcript('第二句')
    ws.event(created('resp_1'))
    ws.event({ type: 'response.output_text.delta', response_id: 'resp_1', delta: '好的' })
    expect(cb.onReplyDelta).toHaveBeenCalledWith('好的')
    expect(cb.onReplyFailed).not.toHaveBeenCalled()
    session.close()
  })

  it('does not report a lost reply on disconnect while the timeout is paused for speech', async () => {
    const session = await connected()
    const ws = FakeSocket.last
    ws.event({ type: 'conversation.item.input_audio_transcription.completed', transcript: '第一句' })
    ws.event({ type: 'input_audio_buffer.speech_started' })
    ws.drop()
    expect(cb.onReplyFailed).toHaveBeenCalledTimes(1)
    session.close()
  })

  it('shows nothing of a reply that starts only after its turn was given up, and works again on the next utterance', async () => {
    const session = await connected()
    const ws = FakeSocket.last
    const transcript = (text: string) => ws.event({ type: 'conversation.item.input_audio_transcription.completed', transcript: text })
    transcript('第一句')
    vi.advanceTimersByTime(10_000)
    ws.event(created('late'))
    ws.event({ type: 'response.output_text.delta', response_id: 'late', delta: '太晚了' })
    ws.event(audioDelta('late'))
    ws.event(done('late'))
    expect(cb.onReplyDelta).not.toHaveBeenCalled()
    expect(audio.sources).toHaveLength(0)

    transcript('第二句')
    ws.event(created('resp_2'))
    ws.event({ type: 'response.output_text.delta', response_id: 'resp_2', delta: '好的' })
    expect(cb.onReplyDelta).toHaveBeenCalledWith('好的')
    session.close()
  })

  it('keeps the turn open when the server cancels the reply before any text, so the timeout can still fail it', async () => {
    const session = await connected()
    const ws = FakeSocket.last
    ws.event({ type: 'conversation.item.input_audio_transcription.completed', transcript: '合成的發言' })
    ws.event(created('resp_1'))
    ws.event(done('resp_1', 'cancelled'))
    expect(cb.onReplyEnd).not.toHaveBeenCalled()
    vi.advanceTimersByTime(25_000)
    expect(cb.onReplyFailed).toHaveBeenCalledTimes(1)
    expect(cb.onNotice).toHaveBeenCalledWith('turnFailed')
    expect(cb.onClosed).not.toHaveBeenCalled()
    session.close()
  })

  describe('a failure the server says is recoverable', () => {
    it.each(['ai_failed', 'tts_failed'])('only fails the turn on %s and keeps listening', async (code) => {
      const session = await connected()
      const ws = FakeSocket.last
      ws.event({ type: 'conversation.item.input_audio_transcription.completed', transcript: '合成的發言' })
      ws.event(created('resp_1'))
      ws.event({ type: 'socrates.turn.failed', code, recoverable: true })
      expect(cb.onReplyFailed).toHaveBeenCalledTimes(1)
      expect(cb.onNotice).toHaveBeenCalledWith('turnFailed')
      expect(cb.onPhase).toHaveBeenLastCalledWith('listening')
      expect(cb.onSettled).toHaveBeenCalledTimes(1)
      expect(cb.onClosed).not.toHaveBeenCalled()
      expect(micClose).not.toHaveBeenCalled()
      session.close()
    })

    it('does not mark the reply failed when its text already showed up, only ends it', async () => {
      const session = await connected()
      const ws = FakeSocket.last
      ws.event(created('resp_1'))
      ws.event({ type: 'response.output_text.delta', response_id: 'resp_1', delta: '你' })
      ws.event({ type: 'socrates.turn.failed', code: 'tts_failed', recoverable: true })
      expect(cb.onReplyFailed).not.toHaveBeenCalled()
      expect(cb.onReplyEnd).toHaveBeenCalledTimes(1)
      expect(cb.onClosed).not.toHaveBeenCalled()
      session.close()
    })

    it.each(['asr_failed', 'vad_failed'])('only asks to say it again on %s', async (code) => {
      const session = await connected()
      const ws = FakeSocket.last
      ws.event({ type: 'input_audio_buffer.speech_stopped' })
      expect(cb.onPhase).toHaveBeenLastCalledWith('transcribing')
      ws.event({ type: 'socrates.turn.failed', code, recoverable: true })
      expect(cb.onNotice).toHaveBeenCalledWith('recognitionFailed')
      expect(cb.onPhase).toHaveBeenLastCalledWith('listening')
      expect(cb.onReplyFailed).not.toHaveBeenCalled()
      expect(cb.onClosed).not.toHaveBeenCalled()
      session.close()
    })

    it('still ends the session for the classroom AI being unavailable, even if flagged recoverable', async () => {
      await connected()
      FakeSocket.last.event({ type: 'socrates.turn.failed', code: 'classroom_ai_unavailable', recoverable: true })
      expect(cb.onClosed).toHaveBeenCalledWith('classroomUnavailable')
    })
  })

  it('leaves “transcribing” and says nothing was heard when the server discards an empty utterance', async () => {
    const session = await connected()
    const ws = FakeSocket.last
    ws.event({ type: 'input_audio_buffer.speech_stopped' })
    expect(cb.onPhase).toHaveBeenLastCalledWith('transcribing')
    ws.event({ type: 'socrates.turn.discarded', reason: 'empty_transcript' })
    expect(cb.onPhase).toHaveBeenLastCalledWith('listening')
    expect(cb.onNotice).toHaveBeenCalledWith('noSpeech')
    expect(cb.onClosed).not.toHaveBeenCalled()
    session.close()
  })

  it('stops waiting for a reply when a barge-in turns out to be an empty utterance', async () => {
    const session = await connected()
    const ws = FakeSocket.last
    ws.event({ type: 'conversation.item.input_audio_transcription.completed', transcript: '合成的發言' })
    ws.event(created('resp_1'))
    ws.event(done('resp_1', 'cancelled'))
    ws.event({ type: 'socrates.turn.discarded', reason: 'empty_transcript' })
    vi.advanceTimersByTime(60_000)
    expect(cb.onPhase).toHaveBeenLastCalledWith('listening')
    expect(cb.onReplyFailed).not.toHaveBeenCalled()
    session.close()
  })

  it('stops timing once the reply has opened, however slowly the first text comes', async () => {
    const session = await connected()
    const ws = FakeSocket.last
    ws.event({ type: 'conversation.item.input_audio_transcription.completed', transcript: '合成的發言' })
    ws.event(created('resp_1'))
    vi.advanceTimersByTime(120_000)
    expect(cb.onReplyFailed).not.toHaveBeenCalled()
    expect(cb.onClosed).not.toHaveBeenCalled()
    session.close()
  })

  it('does not fail the turn when the reply starts within 10 seconds', async () => {
    const session = await connected()
    const ws = FakeSocket.last
    ws.event({ type: 'conversation.item.input_audio_transcription.completed', transcript: '合成的發言' })
    vi.advanceTimersByTime(5_000)
    ws.event(created('resp_1'))
    ws.event({ type: 'response.output_text.delta', response_id: 'resp_1', delta: '你' })
    vi.advanceTimersByTime(60_000)
    expect(cb.onReplyFailed).not.toHaveBeenCalled()
    expect(cb.onClosed).not.toHaveBeenCalled()
    session.close()
  })

  it('times the reply from the latest transcript and fails only once', async () => {
    await connected()
    const ws = FakeSocket.last
    const transcript = (text: string) => ws.event({ type: 'conversation.item.input_audio_transcription.completed', transcript: text })
    transcript('第一句')
    vi.advanceTimersByTime(6_000)
    transcript('第二句')
    vi.advanceTimersByTime(6_000)
    expect(cb.onReplyFailed).not.toHaveBeenCalled()
    vi.advanceTimersByTime(4_000)
    expect(cb.onReplyFailed).toHaveBeenCalledTimes(1)
    vi.advanceTimersByTime(60_000)
    expect(cb.onReplyFailed).toHaveBeenCalledTimes(1)
    expect(cb.onClosed).not.toHaveBeenCalled()
  })

  it('does not fail the turn a second time after the server already reported it', async () => {
    await connected()
    const ws = FakeSocket.last
    ws.event({ type: 'conversation.item.input_audio_transcription.completed', transcript: '合成的發言' })
    ws.event({ type: 'socrates.turn.failed' })
    vi.advanceTimersByTime(60_000)
    expect(cb.onReplyFailed).toHaveBeenCalledTimes(1)
    expect(cb.onClosed).toHaveBeenCalledTimes(1)
  })

  it('does not fire the reply timeout after the connection dropped or the session was closed', async () => {
    await connected()
    const dropped = FakeSocket.last
    dropped.event({ type: 'conversation.item.input_audio_transcription.completed', transcript: '合成的發言' })
    dropped.drop()
    // 斷線時這一輪就標成失敗了（回覆不會再來）；之後逾時計時器不能再讓它失敗第二次
    expect(cb.onReplyFailed).toHaveBeenCalledTimes(1)
    // 重連都沒回應（每次 10 秒、間隔逐次拉長）直到放棄
    vi.advanceTimersByTime(180_000)
    expect(cb.onReplyFailed).toHaveBeenCalledTimes(1)
    expect(cb.onClosed).toHaveBeenCalledTimes(1)
    expect(cb.onClosed).toHaveBeenCalledWith('lost')

    const session = await connected()
    FakeSocket.last.event({ type: 'conversation.item.input_audio_transcription.completed', transcript: '合成的發言' })
    session.close()
    vi.advanceTimersByTime(60_000)
    // 手動結束的這一場不會再讓任何一輪失敗（計數仍是上一場的那一次）
    expect(cb.onReplyFailed).toHaveBeenCalledTimes(1)
    expect(cb.onClosed).toHaveBeenCalledTimes(1)
  })

  it('traces speech and reply events by type for diagnosis, never the transcript', async () => {
    const info = vi.spyOn(console, 'info').mockImplementation(() => {})
    const session = await connected()
    const ws = FakeSocket.last
    ws.event({ type: 'input_audio_buffer.speech_started' })
    ws.event({ type: 'input_audio_buffer.speech_stopped' })
    ws.event({ type: 'conversation.item.input_audio_transcription.completed', transcript: 'SECRETTRANSCRIPT' })
    ws.event(created('resp_1'))
    ws.event(done('resp_1', 'cancelled'))
    const traced = info.mock.calls.map((c) => c.join(' ')).join('\n')
    for (const type of [
      'input_audio_buffer.speech_started',
      'input_audio_buffer.speech_stopped',
      'conversation.item.input_audio_transcription.completed',
      'response.created',
      'response.done',
    ]) {
      expect(traced).toContain(type)
    }
    expect(traced).toContain('cancelled')
    expect(traced).not.toContain('SECRETTRANSCRIPT')
    info.mockRestore()
    session.close()
  })

  it('never writes a server-supplied status with control characters into the console', async () => {
    const info = vi.spyOn(console, 'info').mockImplementation(() => {})
    const session = await connected()
    const ws = FakeSocket.last
    ws.event(created('resp_1'))
    ws.event(done('resp_1', 'cancelled\n[voice] forged entry'))
    const traced = info.mock.calls.map((c) => c.join(' ')).join('\n')
    expect(traced).not.toContain('forged')
    expect(traced).not.toContain('\n[voice] forged')
    info.mockRestore()
    session.close()
  })

  it('settles when interrupted after the server already finished the reply', async () => {
    const session = await connected()
    const ws = FakeSocket.last
    ws.event(created('resp_1'))
    ws.event(audioDelta('resp_1'))
    ws.event(done('resp_1'))
    session.interrupt()
    expect(cb.onSettled).toHaveBeenCalledTimes(1)
    session.close()
  })

  it('ignores speech while no reply is open', async () => {
    const session = await connected()
    FakeSocket.last.event({ type: 'input_audio_buffer.speech_started' })
    expect(FakeSocket.last.ofType('conversation.item.truncate')).toHaveLength(0)
    expect(FakeSocket.last.ofType('response.cancel')).toHaveLength(0)
    session.close()
  })

  it('interrupt cancels the reply with an event the server accepts', async () => {
    const session = await connected()
    const ws = FakeSocket.last
    ws.event(created('resp_1'))
    ws.event(audioDelta('resp_1'))
    session.interrupt()
    expect(audio.sources[0]!.stop).toHaveBeenCalled()
    const [cancel] = ws.ofType('response.cancel')
    expect(Object.keys(cancel!).sort()).toEqual(['event_id', 'type'])
    expect(ws.ofType('conversation.item.truncate')).toHaveLength(1)
    session.close()
  })

  it('interrupt with nothing playing sends nothing', async () => {
    const session = await connected()
    session.interrupt()
    expect(FakeSocket.last.ofType('response.cancel')).toHaveLength(0)
    session.close()
  })

  describe('with barge-in off', () => {
    const levels = (e: Record<string, unknown>) => [...decodePcm16(e.audio as string)]

    it('keeps sending silence during a reply, so seq stays contiguous and the voice detector keeps running', async () => {
      const session = await connected(false)
      const ws = FakeSocket.last
      sendFrame()
      ws.event(created('resp_1'))
      sendFrame()
      ws.event(audioDelta('resp_1'))
      sendFrame()
      const appends = ws.ofType('input_audio_buffer.append')
      expect(appends.map((e) => (e.sglang as { seq: number }).seq)).toEqual([0, 1, 2])
      expect(Math.max(...levels(appends[0]!))).toBeGreaterThan(0)
      expect(Math.max(...levels(appends[1]!))).toBe(0)
      expect(Math.max(...levels(appends[2]!))).toBe(0)
      session.close()
    })

    it('opens the microphone again when the reply was played', async () => {
      const session = await connected(false)
      const ws = FakeSocket.last
      ws.event(created('resp_1'))
      ws.event(audioDelta('resp_1'))
      ws.event(done('resp_1'))
      audio.sources[0]!.onended?.()
      sendFrame()
      expect(Math.max(...levels(ws.ofType('input_audio_buffer.append')[0]!))).toBeGreaterThan(0)
      session.close()
    })

    it('opens the microphone again after a manual interrupt', async () => {
      const session = await connected(false)
      const ws = FakeSocket.last
      ws.event(created('resp_1'))
      ws.event(audioDelta('resp_1'))
      session.interrupt()
      sendFrame()
      expect(Math.max(...levels(ws.ofType('input_audio_buffer.append')[0]!))).toBeGreaterThan(0)
      session.close()
    })

    it('can be turned on during a reply', async () => {
      const session = await connected(false)
      const ws = FakeSocket.last
      ws.event(created('resp_1'))
      session.setInterruptible(true)
      sendFrame()
      expect(Math.max(...levels(ws.ofType('input_audio_buffer.append')[0]!))).toBeGreaterThan(0)
      session.close()
    })
  })

  describe('a connection that fails before the server answered', () => {
    const attempt = async (fail: (ws: FakeSocket) => void) => {
      FakeSocket.last.open()
      await flush()
      fail(FakeSocket.last)
    }
    const ways: [string, (ws: FakeSocket) => void][] = [
      ['closes', (ws) => ws.drop()],
      ['errors', (ws) => ws.onerror?.()],
    ]

    it.each(ways)('is retried with a new socket when it %s, keeping the microphone', async (_name, fail) => {
      createRealtimeSession('conv1', 'zh-TW', cb, true)
      await flush()
      const first = FakeSocket.last
      await attempt(fail)
      expect(cb.onClosed).not.toHaveBeenCalled()
      expect(micClose).not.toHaveBeenCalled()
      vi.advanceTimersByTime(1500)
      expect(FakeSocket.last).not.toBe(first)
      FakeSocket.last.open()
      await flush()
      FakeSocket.last.event({ type: 'sglang.input_audio.accepted', seq: 0 })
      expect(cb.onPhase).toHaveBeenLastCalledWith('listening')
      expect(cb.onClosed).not.toHaveBeenCalled()
      expect(captureStop).toHaveBeenCalledTimes(1)
    })

    it('starts the new socket’s audio from seq 0', async () => {
      createRealtimeSession('conv1', 'zh-TW', cb, true)
      await flush()
      await attempt((ws) => ws.drop())
      sendFrame()
      vi.advanceTimersByTime(1500)
      FakeSocket.last.open()
      await flush()
      sendFrame()
      expect(FakeSocket.last.ofType('input_audio_buffer.append').map((e) => (e.sglang as { seq: number }).seq)).toEqual([0])
    })

    it.each(ways)('reports the service as unreachable after the last retry when it %s', async (_name, fail) => {
      createRealtimeSession('conv1', 'zh-TW', cb, true)
      await flush()
      for (let tries = 0; tries < 3; tries += 1) {
        expect(cb.onClosed).not.toHaveBeenCalled()
        await attempt(fail)
        vi.advanceTimersByTime(3000)
      }
      expect(cb.onClosed).toHaveBeenCalledWith('unreachable')
      expect(cb.onClosed).toHaveBeenCalledTimes(1)
      expect(micClose).toHaveBeenCalled()
    })

    it('is reconnected on a new socket once the server answered and then dropped, keeping the microphone', async () => {
      await connected()
      const first = FakeSocket.last
      first.drop()
      expect(cb.onPhase).toHaveBeenLastCalledWith('connecting')
      expect(cb.onClosed).not.toHaveBeenCalled()
      expect(micClose).not.toHaveBeenCalled()
      vi.advanceTimersByTime(500)
      const second = FakeSocket.last
      expect(second).not.toBe(first)
      second.open()
      await flush()
      second.event({ type: 'sglang.input_audio.accepted', seq: 0 })
      expect(cb.onPhase).toHaveBeenLastCalledWith('listening')
      expect(cb.onNotice).toHaveBeenCalledWith('reconnected')
      expect(cb.onClosed).not.toHaveBeenCalled()
      // 新的 socket 從 seq 0 開始上傳
      sendFrame()
      expect(second.ofType('input_audio_buffer.append').map((e) => (e.sglang as { seq: number }).seq)).toEqual([0])
    })

    it('ends the reply that was cut off by the drop and asks the host to resync', async () => {
      await connected()
      const ws = FakeSocket.last
      ws.event(created('resp_1'))
      ws.event(audioDelta('resp_1'))
      ws.drop()
      expect(cb.onReplyEnd).toHaveBeenCalledTimes(1)
      expect(cb.onSettled).toHaveBeenCalledTimes(1)
      expect(audio.sources[0]!.stop).toHaveBeenCalled()
      expect(captureStop).toHaveBeenCalled()
    })

    it('marks a turn failed when the drop comes before its reply opened', async () => {
      await connected()
      const ws = FakeSocket.last
      ws.event({ type: 'conversation.item.input_audio_transcription.completed', transcript: '合成的發言' })
      ws.drop()
      expect(cb.onReplyFailed).toHaveBeenCalledTimes(1)
      expect(cb.onSettled).toHaveBeenCalledTimes(1)
    })

    it('gives up as a lost connection after the last reconnect attempt', async () => {
      await connected()
      FakeSocket.last.drop()
      for (let tries = 0; tries < 6; tries += 1) {
        expect(cb.onClosed).not.toHaveBeenCalled()
        vi.advanceTimersByTime(8_000)
        FakeSocket.last.drop()
      }
      expect(cb.onClosed).toHaveBeenCalledWith('lost')
      expect(cb.onClosed).toHaveBeenCalledTimes(1)
      expect(micClose).toHaveBeenCalled()
    })

    it('keeps trying when a reconnect gets no answer at all', async () => {
      await connected()
      FakeSocket.last.drop()
      vi.advanceTimersByTime(500)
      const silent = FakeSocket.last
      silent.open()
      await flush()
      await vi.advanceTimersByTimeAsync(10_000)
      expect(silent.close).toHaveBeenCalled()
      expect(cb.onClosed).not.toHaveBeenCalled()
      await vi.advanceTimersByTimeAsync(1_000)
      expect(FakeSocket.last).not.toBe(silent)
    })

    it('does not reset the attempts of a server that accepts and immediately hangs up', async () => {
      await connected()
      let hangUps = 0
      FakeSocket.last.drop()
      while (!vi.mocked(cb.onClosed).mock.calls.length && hangUps < 20) {
        vi.advanceTimersByTime(8_000)
        const ws = FakeSocket.last
        ws.open()
        await flush()
        ws.event({ type: 'sglang.input_audio.accepted', seq: 0 })
        ws.drop()
        hangUps += 1
      }
      expect(cb.onClosed).toHaveBeenCalledWith('lost')
      expect(hangUps).toBeLessThan(20)
    })

    it('starts counting again once a reconnected connection stayed up for a while', async () => {
      await connected()
      for (let round = 0; round < 8; round += 1) {
        FakeSocket.last.drop()
        vi.advanceTimersByTime(500)
        const ws = FakeSocket.last
        ws.open()
        await flush()
        ws.event({ type: 'sglang.input_audio.accepted', seq: 0 })
        vi.advanceTimersByTime(10_000)
      }
      expect(cb.onClosed).not.toHaveBeenCalled()
    })

    it('counts one failure once even when the browser reports both an error and a close', async () => {
      createRealtimeSession('conv1', 'zh-TW', cb, true)
      await flush()
      FakeSocket.last.open()
      await flush()
      const first = FakeSocket.last
      first.onerror?.()
      first.drop()
      vi.advanceTimersByTime(1500)
      const second = FakeSocket.last
      expect(second).not.toBe(first)
      vi.advanceTimersByTime(5000)
      expect(FakeSocket.last).toBe(second)
    })

    it('is not retried after the session was closed', async () => {
      const session = createRealtimeSession('conv1', 'zh-TW', cb, true)
      await flush()
      const first = FakeSocket.last
      await attempt((ws) => ws.drop())
      session.close()
      vi.advanceTimersByTime(5000)
      expect(FakeSocket.last).toBe(first)
    })
  })

  it('gives up when the server stays silent', async () => {
    createRealtimeSession('conv1', 'zh-TW', cb, true)
    await flush()
    FakeSocket.last.open()
    await flush()
    await vi.advanceTimersByTimeAsync(10_000)
    expect(cb.onClosed).toHaveBeenCalledWith('unreachable')
    expect(FakeSocket.last.close).toHaveBeenCalled()
  })

  it('reports a connection that could not be restored, ends the reply and releases everything', async () => {
    await connected()
    const ws = FakeSocket.last
    ws.event(created('resp_1'))
    ws.event(audioDelta('resp_1'))
    ws.drop()
    for (let tries = 0; tries < 6; tries += 1) {
      vi.advanceTimersByTime(8_000)
      FakeSocket.last.drop()
    }
    expect(cb.onClosed).toHaveBeenCalledWith('lost')
    expect(cb.onReplyEnd).toHaveBeenCalledTimes(1)
    expect(audio.sources[0]!.stop).toHaveBeenCalled()
    expect(captureStop).toHaveBeenCalled()
    expect(micClose).toHaveBeenCalled()
    expect(audio.instances[0]!.close).toHaveBeenCalled()
  })

  it('treats a fatal error as lost and keeps going on a recoverable one', async () => {
    await connected()
    const ws = FakeSocket.last
    ws.event({ type: 'error', sglang: { fatal: false }, error: { code: 'invalid_request' } })
    expect(cb.onClosed).not.toHaveBeenCalled()
    ws.event({ type: 'error', sglang: { fatal: true }, error: { code: 'idle_timeout' } })
    expect(cb.onClosed).toHaveBeenCalledWith('lost')
  })

  describe('logging a server error code', () => {
    const logged = async (code: unknown) => {
      const warn = vi.spyOn(console, 'warn').mockImplementation(() => {})
      try {
        await connected()
        FakeSocket.last.event({ type: 'error', sglang: { fatal: false }, error: { code } })
        return warn.mock.calls.flat().map(String).join(' ')
      } finally {
        warn.mockRestore()
      }
    }

    it('logs a well-formed code as is', async () => {
      expect(await logged('invalid_request')).toContain('invalid_request')
    })

    it.each([
      ['a line break that forges another entry', 'x\n[voice] forged entry'],
      ['a carriage return', 'x\r[voice] forged entry'],
      ['an escape sequence', 'x\u001b[31mred'],
      ['an over-long value', 'a'.repeat(65)],
      ['a non-string value', { nested: 'object' }],
      ['an empty string', ''],
    ])('does not echo %s from the server', async (_name, code) => {
      const out = await logged(code)
      expect(out).toContain('unknown')
      expect(out).not.toContain('forged')
      expect([...out].filter((ch) => ch.charCodeAt(0) < 32)).toEqual([])
      expect(out).not.toContain('aaaaaaaa')
      expect(out).not.toContain('object')
    })
  })

  it.each([
    ['permission', 'permission'],
    ['no-device', 'device'],
    ['busy', 'device'],
    ['unsupported', 'unavailable'],
  ] as const)('maps microphone failure %s without opening a socket', async (kind, reason) => {
    vi.mocked(openMicrophone).mockRejectedValueOnce(new MicrophoneError(kind))
    const before = FakeSocket.last
    createRealtimeSession('conv1', 'zh-TW', cb, true)
    await flush()
    expect(cb.onClosed).toHaveBeenCalledWith(reason)
    expect(FakeSocket.last).toBe(before)
    expect(audio.instances[0]!.close).toHaveBeenCalled()
  })

  it('treats losing the microphone as a device failure', async () => {
    await connected()
    micEvents.onEnded?.()
    expect(cb.onClosed).toHaveBeenCalledWith('device')
    expect(FakeSocket.last.close).toHaveBeenCalled()
  })

  it('close releases everything once and stays silent', async () => {
    const session = await connected()
    session.close()
    session.close()
    expect(FakeSocket.last.close).toHaveBeenCalledTimes(1)
    expect(captureStop).toHaveBeenCalledTimes(1)
    expect(micClose).toHaveBeenCalledTimes(1)
    expect(audio.instances[0]!.close).toHaveBeenCalledTimes(1)
    expect(cb.onClosed).not.toHaveBeenCalled()
  })

  it('a microphone opened after close is released and no socket is opened', async () => {
    let finish: (mic: never) => void = () => {}
    vi.mocked(openMicrophone).mockImplementationOnce(
      ({ signal } = {}) =>
        new Promise((resolve, reject) => {
          finish = resolve as never
          signal?.addEventListener('abort', () => reject(new MicrophoneError('aborted')))
        }),
    )
    const before = FakeSocket.last
    const session = createRealtimeSession('conv1', 'zh-TW', cb, true)
    session.close()
    await flush()
    finish({} as never)
    await flush()
    expect(FakeSocket.last).toBe(before)
    expect(cb.onClosed).not.toHaveBeenCalled()
  })

  it('stops the capture when it finishes starting after close', async () => {
    let finish: (c: { stop: () => void }) => void = () => {}
    vi.mocked(startFrameCapture).mockImplementationOnce(() => new Promise((resolve) => (finish = resolve)))
    const session = createRealtimeSession('conv1', 'zh-TW', cb, true)
    await flush()
    FakeSocket.last.open()
    await flush()
    session.close()
    finish({ stop: captureStop })
    await flush()
    expect(captureStop).toHaveBeenCalled()
  })

  describe('microphone permission decides whether the socket opens in parallel', () => {
    const settle = async () => {
      for (let i = 0; i < 20; i += 1) await Promise.resolve()
    }
    const stubPermission = (state: string) => {
      vi.stubGlobal('navigator', { permissions: { query: vi.fn(() => Promise.resolve({ state })) } })
    }
    /** 麥克風停在 getUserMedia：由測試決定何時成功或失敗 */
    function pendingMicrophone() {
      let resolve: (mic: never) => void = () => {}
      let reject: (e: unknown) => void = () => {}
      vi.mocked(openMicrophone).mockImplementationOnce(
        () =>
          new Promise((res, rej) => {
            resolve = res as never
            reject = rej
          }),
      )
      return {
        resolve: () => resolve({ stream: {} as MediaStream, diagnostics: { features: {} }, close: micClose } as never),
        reject: (e: unknown) => reject(e),
      }
    }
    const accepted = { type: 'sglang.input_audio.accepted', seq: 0 }

    it('opens the socket before the microphone is ready when permission is already granted', async () => {
      stubPermission('granted')
      const mic = pendingMicrophone()
      const before = FakeSocket.last
      const session = createRealtimeSession('conv1', 'zh-TW', cb, true)
      await settle()
      expect(FakeSocket.last).not.toBe(before)
      FakeSocket.last.open()
      await settle()
      expect(startFrameCapture).not.toHaveBeenCalled()

      mic.resolve()
      await settle()
      expect(startFrameCapture).toHaveBeenCalledTimes(1)
      session.close()
    })

    it('waits for the microphone before reporting listening, whichever side is slower', async () => {
      stubPermission('granted')
      const mic = pendingMicrophone()
      const session = createRealtimeSession('conv1', 'zh-TW', cb, true)
      await settle()
      FakeSocket.last.open()
      FakeSocket.last.event(accepted)
      await settle()
      expect(cb.onPhase).not.toHaveBeenCalledWith('listening')
      mic.resolve()
      await settle()
      expect(cb.onPhase).toHaveBeenLastCalledWith('listening')
      session.close()
    })

    it('keeps the old order when permission is not granted yet: no socket until the microphone is open', async () => {
      stubPermission('prompt')
      const mic = pendingMicrophone()
      const before = FakeSocket.last
      const session = createRealtimeSession('conv1', 'zh-TW', cb, true)
      await settle()
      expect(FakeSocket.last).toBe(before)
      mic.resolve()
      await settle()
      expect(FakeSocket.last).not.toBe(before)
      session.close()
    })

    it('treats an unavailable permissions api as not granted', async () => {
      vi.stubGlobal('navigator', {})
      const mic = pendingMicrophone()
      const before = FakeSocket.last
      const session = createRealtimeSession('conv1', 'zh-TW', cb, true)
      await settle()
      expect(FakeSocket.last).toBe(before)
      mic.resolve()
      await settle()
      expect(FakeSocket.last).not.toBe(before)
      session.close()
    })

    it('opens only one socket when the microphone is ready before the permission answer', async () => {
      let answer: (status: { state: string }) => void = () => {}
      vi.stubGlobal('navigator', { permissions: { query: vi.fn(() => new Promise((resolve) => (answer = resolve))) } })
      const session = createRealtimeSession('conv1', 'zh-TW', cb, true)
      await settle()
      const ws = FakeSocket.last
      answer({ state: 'granted' })
      await settle()
      expect(FakeSocket.last).toBe(ws)
      expect(ws.close).not.toHaveBeenCalled()
      session.close()
    })

    it('closes the early socket when the microphone is refused', async () => {
      stubPermission('granted')
      const mic = pendingMicrophone()
      const session = createRealtimeSession('conv1', 'zh-TW', cb, true)
      await settle()
      const ws = FakeSocket.last
      ws.open()
      mic.reject(new MicrophoneError('permission'))
      await settle()
      expect(cb.onClosed).toHaveBeenCalledWith('permission')
      expect(cb.onClosed).toHaveBeenCalledTimes(1)
      expect(ws.close).toHaveBeenCalled()
      expect(startFrameCapture).not.toHaveBeenCalled()
      session.close()
    })

    it('retries a failed early connection without waiting for or re-opening the microphone', async () => {
      stubPermission('granted')
      const mic = pendingMicrophone()
      const session = createRealtimeSession('conv1', 'zh-TW', cb, true)
      await settle()
      const first = FakeSocket.last
      first.drop()
      await settle()
      await vi.advanceTimersByTimeAsync(1000)
      const second = FakeSocket.last
      expect(second).not.toBe(first)
      second.open()
      mic.resolve()
      await settle()
      expect(openMicrophone).toHaveBeenCalledTimes(1)
      expect(startFrameCapture).toHaveBeenCalledTimes(1)
      session.close()
    })
  })
})
