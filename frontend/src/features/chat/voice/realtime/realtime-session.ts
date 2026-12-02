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

export function realtimeUrl(conversationId: string, location: Pick<Location, 'protocol' | 'host'> = window.location): string {
  const scheme = location.protocol === 'https:' ? 'wss:' : 'ws:'
  return `${scheme}//${location.host}/api/conversations/${conversationId}/voice`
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
export function createRealtimeSession(conversationId: string, cb: RealtimeCallbacks, interruptible: boolean): RealtimeSession {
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

  const startCapture = async (microphone: Microphone) => {
    const down = createDownsampler(ctx.sampleRate, INPUT_RATE)
    const started = await startFrameCapture(ctx, microphone.stream, {
      frameMs: FRAME_MS,
      signal: ctrl.signal,
      onFrame({ samples }) {
        if (closed) return
        const pcm = down(samples)
        if (pcm.length === 0) return
        // 伺服器的開口偵測只看收到的音訊，停送會卡住這一輪；序號也必須連續，所以靜音照送
        if (!allowInterrupt && reply && !reply.interrupted) pcm.fill(0)
        send({ type: 'input_audio_buffer.append', audio: encodePcm16(pcm), sglang: { seq } })
        seq += 1
      },
      onError: () => fail('unavailable'),
    })
    if (closed) started.stop()
    else capture = started
  }

  const connect = (microphone: Microphone) => {
    const ws = new WebSocket(realtimeUrl(conversationId))
    socket = ws
    watchdog = window.setTimeout(() => fail('unreachable'), CONNECT_TIMEOUT_MS)
    ws.onopen = () => {
      startCapture(microphone).catch((e: unknown) => {
        if (closed) return
        console.warn('[voice] capture failed:', e)
        fail('unavailable')
      })
    }
    ws.onmessage = (e: MessageEvent<string>) => onEvent(JSON.parse(e.data) as ServerEvent)
    const dropped = () => fail(answered ? 'lost' : 'unreachable')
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
