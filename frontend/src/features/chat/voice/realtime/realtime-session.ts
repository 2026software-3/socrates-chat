import { BARGE_IN_DETECTOR } from '@/features/chat/voice/config'
import { startFrameCapture, type FrameCapture } from '@/features/chat/voice/audio/frame-capture'
import { MicrophoneError, openMicrophone, type Microphone, type MicrophoneDiagnostics } from '@/features/chat/voice/audio/microphone'
import { createSpeechDetector, type SpeechDetector } from '@/features/chat/voice/audio/speech-detector'
import { createDownsampler, decodePcm16, encodePcm16 } from '@/features/chat/voice/realtime/pcm'
import { createPcmPlayer, type PcmPlayer } from '@/features/chat/voice/realtime/pcm-player'

const INPUT_RATE = 16_000
const OUTPUT_RATE = 24_000
const FRAME_MS = 100
/** 瀏覽器讀不到 WebSocket 升級失敗的原因，也可能連上後端但 cascade 沒回應。 */
const CONNECT_TIMEOUT_MS = 10_000
const REPLY_TIMEOUT_MS = 10_000
/**
 * 連上之前失敗（被拒絕、升級失敗、剛好撞上上一場還沒釋放）就換一個新的 socket 再試，麥克風不放掉。
 * 瀏覽器讀不到 WebSocket 升級被拒絕的原因（例如 409 上一場還在收尾），重試比一次失敗就停用即時語音更合理。
 */
const CONNECT_RETRY_DELAYS_MS = [1000, 2000]
/**
 * 播放時喇叭的聲音會被麥克風收回去。喇叭聲停止後房間的殘響還會再留一下，這段時間照樣把關。
 */
const ECHO_TAIL_MS = 500
/** 判定開口前的音訊先留著，確認是學生開口後補送，句首才不會被吃掉。 */
const HELD_FRAMES = 6

const TRACED_EVENTS = new Set([
  'input_audio_buffer.speech_started',
  'input_audio_buffer.speech_stopped',
  'conversation.item.input_audio_transcription.completed',
  'response.created',
  'response.done',
  'socrates.turn.failed',
])

export type RealtimePhase = 'connecting' | 'listening' | 'transcribing' | 'waiting' | 'speaking'

export type RealtimeCloseReason = 'unreachable' | 'lost' | 'replyFailed' | 'classroomUnavailable' | 'permission' | 'device' | 'unavailable'

export type RealtimeCallbacks = {
  onPhase: (phase: RealtimePhase) => void
  onMicrophone: (diagnostics: MicrophoneDiagnostics) => void
  onTranscript: (text: string) => void
  onReplyDelta: (text: string) => void
  onReplyEnd: () => void
  onReplyFailed: () => void
  onSettled: () => void
  onClosed: (reason: RealtimeCloseReason) => void
}

export type RealtimeSession = {
  interrupt: () => void
  setInterruptible: (on: boolean) => void
  close: () => void
}

type Reply = {
  id: string
  item?: string
  interrupted: boolean
  serverDone: boolean
  textEnded: boolean
  hasOutput: boolean
  /** 已經收到聲音：從這一刻起喇叭才會出聲，麥克風才可能收到回音。 */
  audible: boolean
}

type EchoGate = { detector: SpeechDetector; confirmed: boolean }

type ServerEvent = {
  type: string
  transcript?: string
  delta?: string
  response_id?: string
  item_id?: string
  response?: { id?: string; status?: string }
  sglang?: { fatal?: boolean }
  error?: { code?: string }
  code?: string
}

/** `language` 是學生目前的介面語言：伺服器以它辨識、合成，這場語音送出的訊息也以它回覆。 */
export function realtimeUrl(
  conversationId: string,
  language: string,
  location: Pick<Location, 'protocol' | 'host'> = window.location,
): string {
  const scheme = location.protocol === 'https:' ? 'wss:' : 'ws:'
  return `${scheme}//${location.host}/api/conversations/${conversationId}/voice?language=${encodeURIComponent(language)}`
}

const microphoneReason = (e: unknown): RealtimeCloseReason => {
  switch (e instanceof MicrophoneError ? e.kind : 'failed') {
    case 'permission':
      return 'permission'
    case 'no-device':
    case 'busy':
      return 'device'
    default:
      return 'unavailable'
  }
}

const loggableCode = (code: unknown): string => (typeof code === 'string' && /^[\w.-]{1,64}$/.test(code) ? code : 'unknown')

/** 必須在使用者手勢內呼叫：AudioContext 要在這裡喚醒，之後才能沒有手勢地播放。 */
export function createRealtimeSession(
  conversationId: string,
  language: string,
  cb: RealtimeCallbacks,
  interruptible: boolean,
): RealtimeSession {
  const ctrl = new AbortController()
  const ctx = new AudioContext({ latencyHint: 'interactive' })
  const player: PcmPlayer = createPcmPlayer(ctx, OUTPUT_RATE, () => settle(true))
  let mic: Microphone | undefined
  let capture: FrameCapture | undefined
  let socket: WebSocket | undefined
  let watchdog: number | undefined
  let replyWatchdog: number | undefined
  let closed = false
  let answered = false
  let seq = 0
  let reply: Reply | undefined
  let lastPhase: RealtimePhase | undefined
  let allowInterrupt = interruptible
  let attempts = 0
  let retryTimer: number | undefined
  let gate: EchoGate | undefined
  let held: Int16Array[] = []
  let tailUntil = 0

  ctx.resume().catch((e: unknown) => console.warn('[voice] audio context did not resume:', e))

  const phase = (next: RealtimePhase) => {
    if (next === lastPhase) return
    lastPhase = next
    cb.onPhase(next)
  }

  const release = () => {
    closed = true
    ctrl.abort()
    window.clearTimeout(watchdog)
    window.clearTimeout(replyWatchdog)
    window.clearTimeout(retryTimer)
    capture?.stop()
    capture = undefined
    mic?.close()
    mic = undefined
    player.clear()
    if (socket) {
      socket.onopen = null
      socket.onmessage = null
      socket.onerror = null
      socket.onclose = null
      socket.close()
      socket = undefined
    }
    ctx.close().catch((e: unknown) => console.warn('[voice] audio context did not close:', e))
  }

  const armReplyWatchdog = () => {
    window.clearTimeout(replyWatchdog)
    replyWatchdog = window.setTimeout(() => {
      cb.onReplyFailed()
      fail('replyFailed')
    }, REPLY_TIMEOUT_MS)
  }

  const endText = (r: Reply) => {
    if (r.textEnded) return
    r.textEnded = true
    cb.onReplyEnd()
  }

  const fail = (reason: RealtimeCloseReason) => {
    if (closed) return
    if (reply) endText(reply)
    release()
    cb.onClosed(reason)
  }

  const send = (event: Record<string, unknown>) => {
    if (socket?.readyState === WebSocket.OPEN) {
      socket.send(JSON.stringify({ ...event, event_id: crypto.randomUUID().replaceAll('-', '') }))
    }
  }

  function settle(playedOut = false) {
    if (closed || !reply || !reply.serverDone || player.busy()) return
    reply = undefined
    // 自然唸完才有殘響；被打斷時學生正在說話，不能再壓住他的聲音
    if (playedOut) tailUntil = Date.now() + ECHO_TAIL_MS
    player.clear()
    phase('listening')
    cb.onSettled()
  }

  const cutOff = (r: Reply) => {
    r.interrupted = true
    if (r.item) send({ type: 'conversation.item.truncate', item_id: r.item, content_index: 0, audio_end_ms: player.playedMs() })
    player.clear()
    endText(r)
    phase('listening')
    settle()
  }

  const onEvent = (event: ServerEvent) => {
    if (TRACED_EVENTS.has(event.type)) {
      console.info('[voice] event', loggableCode(event.type), event.response?.status === undefined ? '' : loggableCode(event.response.status), Math.round(performance.now()))
    }
    if (!answered) {
      answered = true
      window.clearTimeout(watchdog)
      phase('listening')
    }
    switch (event.type) {
      case 'input_audio_buffer.speech_started':
        if (reply && !reply.interrupted) cutOff(reply)
        break
      case 'input_audio_buffer.speech_stopped':
        if (!reply || reply.interrupted) phase('transcribing')
        break
      case 'conversation.item.input_audio_transcription.completed': {
        const text = event.transcript?.trim()
        if (text) {
          if (reply && !reply.interrupted) {
            send({ type: 'response.cancel' })
            cutOff(reply)
          }
          cb.onTranscript(text)
          armReplyWatchdog()
        }
        break
      }
      case 'response.created':
        window.clearTimeout(replyWatchdog)
        reply = { id: event.response?.id ?? '', interrupted: false, serverDone: false, textEnded: false, hasOutput: false, audible: false }
        resetEchoGate()
        phase('waiting')
        break
      case 'response.output_text.delta':
        window.clearTimeout(replyWatchdog)
        if (reply && !reply.interrupted && event.response_id === reply.id && event.delta) {
          reply.hasOutput = true
          cb.onReplyDelta(event.delta)
        }
        break
      case 'response.output_audio.delta':
        window.clearTimeout(replyWatchdog)
        if (reply && !reply.interrupted && event.response_id === reply.id && event.delta) {
          reply.hasOutput = true
          reply.item = event.item_id
          // 校準要從聲音開始的那一刻算起；先開始校準的話，會把還沒出聲的安靜當成環境音量
          if (!reply.audible) {
            reply.audible = true
            resetEchoGate()
          }
          player.push(decodePcm16(event.delta))
          phase('speaking')
        }
        break
      case 'response.done':
        if (reply && event.response?.id === reply.id && event.response.status === 'cancelled' && !reply.hasOutput) {
          reply = undefined
          phase('transcribing')
          armReplyWatchdog()
        } else if (reply && event.response?.id === reply.id) {
          reply.serverDone = true
          endText(reply)
          settle()
        }
        break
      case 'socrates.turn.failed':
        cb.onReplyFailed()
        fail(event.code === 'classroom_ai_unavailable' ? 'classroomUnavailable' : 'replyFailed')
        break
      case 'error':
        console.warn('[voice] realtime error:', loggableCode(event.error?.code))
        if (event.sglang?.fatal) fail('lost')
        break
      default:
    }
  }

  function resetEchoGate() {
    gate = undefined
    held = []
  }

  /**
   * 回覆出聲期間（以及剛唸完的殘響期間）喇叭聲會被麥克風收回去，伺服器的語音偵測分不出那是不是學生。
   * 這段時間先用 S-05.5 的開口偵測器（要比回音大聲、而且持續夠久）把關：沒確認是學生開口之前上傳靜音，
   * 確認後補送先前留下的音訊，再照常上傳。沒有回覆在出聲時完全不動。
   */
  function guardEcho(samples: Float32Array, pcm: Int16Array): Int16Array[] {
    const echoPossible = (reply !== undefined && !reply.interrupted && reply.audible) || Date.now() < tailUntil
    if (!echoPossible) {
      resetEchoGate()
      return [pcm]
    }
    gate ??= { detector: createSpeechDetector(BARGE_IN_DETECTOR.high), confirmed: false }
    if (!gate.confirmed && gate.detector.push({ samples, sampleRate: ctx.sampleRate })) {
      gate.confirmed = true
      const replay = [...held, pcm]
      held = []
      return replay
    }
    if (gate.confirmed) return [pcm]
    held.push(pcm.slice())
    if (held.length > HELD_FRAMES) held.shift()
    return [new Int16Array(pcm.length)]
  }

  const upload = (pcm: Int16Array) => {
    send({ type: 'input_audio_buffer.append', audio: encodePcm16(pcm), sglang: { seq } })
    seq += 1
  }

  const startCapture = async (microphone: Microphone, ws: WebSocket) => {
    const down = createDownsampler(ctx.sampleRate, INPUT_RATE)
    const started = await startFrameCapture(ctx, microphone.stream, {
      frameMs: FRAME_MS,
      signal: ctrl.signal,
      onFrame({ samples }) {
        if (closed || socket !== ws) return
        const pcm = down(samples)
        if (pcm.length === 0) return
        // 伺服器的開口偵測只看收到的音訊，停送會卡住這一輪；序號也必須連續，所以靜音照送
        if (allowInterrupt) {
          for (const out of guardEcho(samples, pcm)) upload(out)
        } else {
          if (reply && !reply.interrupted) pcm.fill(0)
          upload(pcm)
        }
      },
      onError: () => fail('unavailable'),
    })
    if (closed || socket !== ws) started.stop()
    else capture = started
  }

  const detach = (ws: WebSocket) => {
    ws.onopen = null
    ws.onmessage = null
    ws.onerror = null
    ws.onclose = null
    ws.close()
  }

  /** 連上之前就失敗：換新的 socket 重試；用完重試次數才當作無法使用。 */
  const retryConnect = (microphone: Microphone, failed: WebSocket) => {
    const delay = CONNECT_RETRY_DELAYS_MS[attempts]
    if (delay === undefined) {
      fail('unreachable')
      return
    }
    attempts += 1
    detach(failed)
    socket = undefined
    capture?.stop()
    capture = undefined
    seq = 0
    window.clearTimeout(watchdog)
    retryTimer = window.setTimeout(() => {
      if (!closed) connect(microphone)
    }, delay)
  }

  const connect = (microphone: Microphone) => {
    const ws = new WebSocket(realtimeUrl(conversationId, language))
    socket = ws
    window.clearTimeout(watchdog)
    watchdog = window.setTimeout(() => fail('unreachable'), CONNECT_TIMEOUT_MS)
    ws.onopen = () => {
      startCapture(microphone, ws).catch((e: unknown) => {
        if (closed || socket !== ws) return
        console.warn('[voice] capture failed:', e)
        fail('unavailable')
      })
    }
    ws.onmessage = (e: MessageEvent<string>) => onEvent(JSON.parse(e.data) as ServerEvent)
    const dropped = () => {
      if (closed || socket !== ws) return
      if (answered) fail('lost')
      else retryConnect(microphone, ws)
    }
    ws.onerror = dropped
    ws.onclose = dropped
  }

  phase('connecting')
  openMicrophone({
    signal: ctrl.signal,
    onEnded: () => fail('device'),
    onMuted: () => fail('device'),
  }).then(
    (microphone) => {
      if (closed) {
        microphone.close()
        return
      }
      mic = microphone
      cb.onMicrophone(microphone.diagnostics)
      connect(microphone)
    },
    (e: unknown) => fail(microphoneReason(e)),
  )

  return {
    interrupt() {
      if (closed || !reply || reply.interrupted) return
      send({ type: 'response.cancel' })
      cutOff(reply)
    },
    setInterruptible(on) {
      allowInterrupt = on
    },
    close() {
      if (!closed) release()
    },
  }
}
