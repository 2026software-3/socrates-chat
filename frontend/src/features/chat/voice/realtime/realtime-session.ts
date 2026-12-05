import { startFrameCapture, type FrameCapture } from '@/features/chat/voice/audio/frame-capture'
import { MicrophoneError, openMicrophone, type Microphone, type MicrophoneDiagnostics } from '@/features/chat/voice/audio/microphone'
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
}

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

/**
 * 麥克風已授權：getUserMedia 不會停在權限提示上，可以和 WebSocket 同時開，連線時間取兩者較長的而不是相加。
 * 第一次授權要等學生按「允許」，伺服器的場次（一位學生一場、有閒置逾時）不能先空等，所以那種情況照舊先開麥克風。
 * 查不到（舊瀏覽器沒有 `permissions` 或不認得 `microphone`）一律當作未授權。
 */
async function microphoneGranted(): Promise<boolean> {
  try {
    const status = await navigator.permissions?.query({ name: 'microphone' as PermissionName })
    return status?.state === 'granted'
  } catch {
    return false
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
  const player: PcmPlayer = createPcmPlayer(ctx, OUTPUT_RATE, () => settle())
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
  /** 已經為哪一條 socket 啟動過擷取，避免 onopen 與麥克風就緒兩邊各啟動一次 */
  let captureFor: WebSocket | undefined

  ctx.resume().catch((e: unknown) => console.warn('[voice] audio context did not resume:', e))

  const phase = (next: RealtimePhase) => {
    if (next === lastPhase) return
    lastPhase = next
    cb.onPhase(next)
  }

  /** 伺服器回了第一個事件、麥克風也開好才算就緒；兩邊並行時誰先到都要等另一邊。 */
  const markListening = () => {
    if (answered && mic && lastPhase === 'connecting') phase('listening')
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

  function settle() {
    if (closed || !reply || !reply.serverDone || player.busy()) return
    reply = undefined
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
      markListening()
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
        reply = { id: event.response?.id ?? '', interrupted: false, serverDone: false, textEnded: false, hasOutput: false }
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
        if (!allowInterrupt && reply && !reply.interrupted) pcm.fill(0)
        upload(pcm)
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

  /** socket 已開、麥克風也到位才開始擷取；兩邊並行時由後到的那一邊觸發，每條 socket 只啟動一次。 */
  const beginCapture = () => {
    const ws = socket
    if (closed || !mic || !ws || ws.readyState !== WebSocket.OPEN || captureFor === ws) return
    captureFor = ws
    startCapture(mic, ws).catch((e: unknown) => {
      if (closed || socket !== ws) return
      console.warn('[voice] capture failed:', e)
      fail('unavailable')
    })
  }

  /** 連上之前就失敗：換新的 socket 重試；用完重試次數才當作無法使用。 */
  const retryConnect = (failed: WebSocket) => {
    const delay = CONNECT_RETRY_DELAYS_MS[attempts]
    if (delay === undefined) {
      fail('unreachable')
      return
    }
    attempts += 1
    detach(failed)
    socket = undefined
    captureFor = undefined
    capture?.stop()
    capture = undefined
    seq = 0
    window.clearTimeout(watchdog)
    retryTimer = window.setTimeout(() => {
      retryTimer = undefined
      connect()
    }, delay)
  }

  /** 沒有 socket、也不在等重試時才開新的；麥克風先到或後到都會呼叫，不會開兩條。 */
  const connect = () => {
    if (closed || socket || retryTimer !== undefined) return
    const ws = new WebSocket(realtimeUrl(conversationId, language))
    socket = ws
    window.clearTimeout(watchdog)
    watchdog = window.setTimeout(() => fail('unreachable'), CONNECT_TIMEOUT_MS)
    ws.onopen = beginCapture
    ws.onmessage = (e: MessageEvent<string>) => onEvent(JSON.parse(e.data) as ServerEvent)
    const dropped = () => {
      if (closed || socket !== ws) return
      if (answered) fail('lost')
      else retryConnect(ws)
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
      // 未授權（或查不到）時 socket 還沒開：現在才開，行為和以前一樣
      connect()
      beginCapture()
      markListening()
    },
    (e: unknown) => fail(microphoneReason(e)),
  )
  microphoneGranted().then(
    (granted) => {
      if (granted) connect()
    },
    () => undefined,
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
