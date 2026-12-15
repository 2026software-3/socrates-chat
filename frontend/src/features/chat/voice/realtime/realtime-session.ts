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
/** 說完一句後學生又開口時，回覆逾時改用這個較長的上限（伺服器會等他說完；太短的雜音不會有「說完」事件，仍要有兜底）。 */
const SPEAKING_REPLY_TIMEOUT_MS = 90_000
/**
 * 連上之前失敗（被拒絕、升級失敗、剛好撞上上一場還沒釋放）就換一個新的 socket 再試，麥克風不放掉。
 * 瀏覽器讀不到 WebSocket 升級被拒絕的原因（例如 409 上一場還在收尾），重試比一次失敗就停用即時語音更合理。
 */
const CONNECT_RETRY_DELAYS_MS = [1000, 2000]
/**
 * 連上之後才斷線（網路抖動、換 Wi-Fi、行動網路切換）：同樣換新的 socket 重連，麥克風不放掉，而不是結束整場語音。
 * 伺服器一位學生同時只許一場；對方沒正常關閉時要等後端的存活偵測（20 秒）才釋放，期間重連會被拒絕（409），
 * 所以間隔拉長、總長度（約 23 秒）要蓋過它。
 */
const RECONNECT_DELAYS_MS = [500, 1000, 2000, 4000, 8000, 8000]
/** 連上後撐過這麼久才算穩定、重連次數歸零；否則「一連上就被關」會變成無限重連。 */
const STABLE_CONNECTION_MS = 10_000

const TRACED_EVENTS = new Set([
  'input_audio_buffer.speech_started',
  'input_audio_buffer.speech_stopped',
  'conversation.item.input_audio_transcription.completed',
  'response.created',
  'response.done',
  'socrates.turn.failed',
  'socrates.turn.discarded',
])

export type RealtimePhase = 'connecting' | 'listening' | 'transcribing' | 'waiting' | 'speaking'

export type RealtimeCloseReason = 'unreachable' | 'lost' | 'replyFailed' | 'classroomUnavailable' | 'permission' | 'device' | 'unavailable'

/**
 * 不結束語音、只提醒學生的狀況：沒聽到內容、這句沒辨識成功、這一輪沒有成功（再說一次或按重試）、連線中斷後已自動重連。
 */
export type RealtimeTurnNotice = 'noSpeech' | 'recognitionFailed' | 'turnFailed' | 'reconnected'

export type RealtimeCallbacks = {
  onNotice: (notice: RealtimeTurnNotice) => void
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
  /** `socrates.turn.failed` 帶 true：只是這一輪失敗，會話還在，可以直接再說一次。 */
  recoverable?: boolean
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
  let stableTimer: number | undefined
  let closed = false
  let answered = false
  /** 曾經連上並收到伺服器的回應：之後的斷線是「中途斷了」，走重連而不是「無法使用即時語音」。 */
  let everAnswered = false
  /** 中途斷線後重連成功時要告訴學生一聲。 */
  let reconnecting = false
  /** 這一輪已被放棄（逾時或失敗）：晚到的回覆事件一律略過，直到學生說下一句。 */
  let ignoreReply = false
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
    window.clearTimeout(stableTimer)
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

  /** 說的話已送出、還在等伺服器開始回覆（學生又開口時倒數改用較長的上限，但仍然在等）。 */
  let replyPending = false

  const clearReplyWatchdog = () => {
    window.clearTimeout(replyWatchdog)
    replyWatchdog = undefined
    replyPending = false
  }

  const awaitingReply = () => replyPending

  const endText = (r: Reply) => {
    if (r.textEnded) return
    r.textEnded = true
    cb.onReplyEnd()
  }

  /**
   * 只放棄這一輪、會話照舊：這一輪標成可重試、停掉播放、回到聆聽，並提醒學生。
   * 學生的話已經存在對話裡，伺服器下一句會併進同一回合，所以不必關麥克風或重連。
   */
  const abandonTurn = (notice: RealtimeTurnNotice) => {
    clearReplyWatchdog()
    ignoreReply = true
    // 已經有字出現在畫面上就不標成失敗（伺服器已保存完整回覆，重新載入後會一致）
    if (!reply?.hasOutput) cb.onReplyFailed()
    if (reply) endText(reply)
    reply = undefined
    player.clear()
    phase('listening')
    cb.onNotice(notice)
    cb.onSettled()
  }

  const armReplyWatchdog = (timeoutMs = REPLY_TIMEOUT_MS) => {
    clearReplyWatchdog()
    replyPending = true
    replyWatchdog = window.setTimeout(() => {
      replyWatchdog = undefined
      // 伺服器這麼久還沒開始回覆：請它取消，並放棄這一輪
      send({ type: 'response.cancel' })
      abandonTurn('turnFailed')
    }, timeoutMs)
  }

  /** 連線中途斷了：這一輪回覆不會再來了，先收尾，重連之後學生可以繼續說。 */
  const loseConnection = () => {
    window.clearTimeout(stableTimer)
    const waiting = awaitingReply()
    clearReplyWatchdog()
    if (waiting && !reply) cb.onReplyFailed()
    if (reply) endText(reply)
    if (waiting || reply) cb.onSettled()
    reply = undefined
    player.clear()
    answered = false
    reconnecting = true
    phase('connecting')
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
      everAnswered = true
      window.clearTimeout(watchdog)
      // 連上後撐過一段時間才算穩定；一連上就被關的伺服器不會讓重連次數歸零而無限重連
      window.clearTimeout(stableTimer)
      stableTimer = window.setTimeout(() => {
        attempts = 0
      }, STABLE_CONNECTION_MS)
      markListening()
      if (reconnecting) {
        reconnecting = false
        cb.onNotice('reconnected')
      }
    }
    // 已放棄的這一輪晚到的回覆（逾時之後才開始）：不顯示也不播放
    if (ignoreReply && event.type.startsWith('response.')) return
    switch (event.type) {
      case 'input_audio_buffer.speech_started':
        if (reply && !reply.interrupted) cutOff(reply)
        // 學生又開口了：伺服器會等他說完才開回覆，不能照一般的 10 秒判逾時
        if (replyPending) armReplyWatchdog(SPEAKING_REPLY_TIMEOUT_MS)
        break
      case 'input_audio_buffer.speech_stopped':
        if (!reply || reply.interrupted) phase('transcribing')
        // 說完了：重新倒數。接下來的辨識結果或雜音通知會再處理這一輪
        if (replyPending) armReplyWatchdog()
        break
      case 'conversation.item.input_audio_transcription.completed': {
        const text = event.transcript?.trim()
        if (text) {
          ignoreReply = false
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
        clearReplyWatchdog()
        reply = { id: event.response?.id ?? '', interrupted: false, serverDone: false, textEnded: false, hasOutput: false }
        phase('waiting')
        break
      case 'response.output_text.delta':
        clearReplyWatchdog()
        if (reply && !reply.interrupted && event.response_id === reply.id && event.delta) {
          reply.hasOutput = true
          cb.onReplyDelta(event.delta)
        }
        break
      case 'response.output_audio.delta':
        clearReplyWatchdog()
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
        console.warn('[voice] turn failed:', loggableCode(event.code))
        if (event.recoverable === true && event.code !== 'classroom_ai_unavailable') {
          // 辨識、語音偵測這一句沒成功：還沒有送出任何訊息，只提醒再說一次。
          // AI 回覆或語音合成這一輪沒成功：標成可重試，會話繼續。
          if (event.code === 'asr_failed' || event.code === 'vad_failed') {
            if (!reply) phase('listening')
            cb.onNotice('recognitionFailed')
          } else {
            abandonTurn('turnFailed')
          }
          break
        }
        cb.onReplyFailed()
        fail(event.code === 'classroom_ai_unavailable' ? 'classroomUnavailable' : 'replyFailed')
        break
      case 'socrates.turn.discarded':
        // 這一句辨識不出內容（雜音）：回到聆聽，不然畫面會一直停在「辨識中」
        clearReplyWatchdog()
        if (!reply || reply.interrupted) phase('listening')
        cb.onNotice('noSpeech')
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

  /**
   * 換新的 socket 重連；用完重試次數才放棄。
   * 從沒連上過：當作即時語音無法使用（`unreachable`，改用瀏覽器語音）。連上過才斷的：結束這場並提示連線中斷（`lost`）。
   */
  const retryConnect = (failed: WebSocket) => {
    const delay = (everAnswered ? RECONNECT_DELAYS_MS : CONNECT_RETRY_DELAYS_MS)[attempts]
    if (delay === undefined) {
      fail(everAnswered ? 'lost' : 'unreachable')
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
    watchdog = window.setTimeout(() => {
      // 重連時伺服器沒回應：再換一個 socket；第一次連線沒回應則直接當作無法使用
      if (everAnswered) retryConnect(ws)
      else fail('unreachable')
    }, CONNECT_TIMEOUT_MS)
    ws.onopen = beginCapture
    ws.onmessage = (e: MessageEvent<string>) => onEvent(JSON.parse(e.data) as ServerEvent)
    const dropped = () => {
      if (closed || socket !== ws) return
      // 連上之後才斷：先收尾進行中的這一輪，再重連（麥克風不放掉）
      if (answered) loseConnection()
      retryConnect(ws)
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
