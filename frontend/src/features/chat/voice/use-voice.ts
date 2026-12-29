import { useCallback, useEffect, useRef, useState } from 'react'
import {
  COUNTDOWN_MS,
  HINT_AFTER_MS,
  MAX_UTTERANCE_MS,
  SILENCE_MS,
  loadAutoSend,
  saveAutoSend,
  speechLang,
} from '@/features/chat/voice/config'
import { createBargeInMonitor, type BargeInMonitor, type BargeInStatus, type PlaybackPath } from '@/features/chat/voice/audio/barge-in'
import {
  createRecognizer,
  pickRecognitionSource,
  type RecognitionSource,
  type Recognizer,
} from '@/features/chat/voice/recognizer'
import { createSentenceSplitter, type SentenceSplitter } from '@/features/chat/voice/sentence-splitter'
import { createSpeaker, type Speaker, type SpeechTurn } from '@/features/chat/voice/speaker'

export type VoiceHost = {
  language: string
  getText: () => string
  setText: (text: string) => void
  send: () => void
  onSource: (source: RecognitionSource) => void
}

export type VoiceMode = 'off' | 'dictate' | 'converse'

type Timers = { silence?: number; countdown?: number; max?: number; hint?: number }

function clearAllTimers(t: Timers) {
  window.clearTimeout(t.silence)
  window.clearInterval(t.countdown)
  window.clearTimeout(t.max)
  window.clearTimeout(t.hint)
}

export type VoicePhase = 'idle' | 'listening' | 'countdown' | 'review' | 'transcribing' | 'waiting' | 'speaking'
export type VoiceNotice =
  | 'permission'
  | 'device'
  | 'unavailable'
  | 'failed'
  | 'speechFailed'
  | 'hint'
  | 'bargeIn'
  | 'queuedSend'

const aboutPlayback = (n: VoiceNotice | undefined) => n === 'bargeIn' || n === 'speechFailed'

export type VoiceReply = { id: string; text: string; status: 'running' | 'complete' | 'failed' }

type ReplyStream = { id: string; take: SentenceSplitter; speech?: SpeechTurn }

export function useVoice(host: VoiceHost, reply: VoiceReply | undefined) {
  const [mode, setModeState] = useState<VoiceMode>('off')
  const [phase, setPhaseState] = useState<VoicePhase>('idle')
  // 備援辨識（OpenAI）要等錄音停止才有文字，停頓偵測不會觸發，只能手動結束（#1025）
  const [manualFinish, setManualFinish] = useState(false)
  const [notice, setNotice] = useState<VoiceNotice>()
  const [countdown, setCountdown] = useState(0)
  const [autoSend, setAutoSendState] = useState(loadAutoSend)
  const [audioStatus, setAudioStatus] = useState<BargeInStatus>({ state: 'idle' })

  const hostRef = useRef(host)
  const modeRef = useRef<VoiceMode>('off')
  const phaseRef = useRef<VoicePhase>('idle')
  const autoSendRef = useRef(autoSend)
  const recRef = useRef<Recognizer>(undefined)
  const speakerRef = useRef<Speaker>(undefined)
  const monitorRef = useRef<BargeInMonitor>(undefined)
  const speakTurnRef = useRef(0)
  const bargedInRef = useRef(false)
  const baseRef = useRef('')
  const sourceRef = useRef<RecognitionSource>('speech-browser')
  const startRef = useRef<(m: Exclude<VoiceMode, 'off'>) => void>(() => {})
  const spokenRef = useRef('')
  const replyRef = useRef<VoiceReply>(undefined)
  const lastReplyRef = useRef<VoiceReply>(undefined)
  const handledReplyRef = useRef<string>(undefined)
  const replyStreamRef = useRef<ReplyStream>(undefined)
  const replyAbandonedRef = useRef(false)
  const pendingSendRef = useRef(false)
  const timers = useRef<Timers>({})

  useEffect(() => {
    hostRef.current = host
  })

  const setPhase = useCallback((p: VoicePhase) => {
    phaseRef.current = p
    setPhaseState(p)
  }, [])
  const setMode = useCallback((m: VoiceMode) => {
    modeRef.current = m
    setModeState(m)
  }, [])

  const clearTimers = useCallback(() => {
    clearAllTimers(timers.current)
    timers.current = {}
    setCountdown(0)
  }, [])

  const ensureSpeaker = useCallback((): Speaker => {
    const lang = hostRef.current.language
    speakerRef.current ??= createSpeaker(speechLang(lang), lang)
    return speakerRef.current
  }, [])

  const ensureMonitor = useCallback((): BargeInMonitor => {
    monitorRef.current ??= createBargeInMonitor({
      onSpeech: () => {
        bargedInRef.current = true
        speakerRef.current?.stop()
      },
      onStatus: setAudioStatus,
    })
    return monitorRef.current
  }, [])

  const stopRecognizer = useCallback(() => {
    const rec = recRef.current
    recRef.current = undefined
    clearTimers()
    rec?.stop()
  }, [clearTimers])

  const submit = useCallback(() => {
    if (!['listening', 'countdown', 'review'].includes(phaseRef.current)) return
    const text = spokenRef.current.trim()
    if (!text) {
      window.clearInterval(timers.current.countdown)
      setCountdown(0)
      setPhase(sourceRef.current === 'speech-openai' ? 'review' : 'listening')
      return
    }
    stopRecognizer()
    setPhase('waiting')
    const replyStatus = replyRef.current?.status
    if (replyStatus === 'running' || replyStatus === 'failed') {
      pendingSendRef.current = true
      if (replyStatus === 'failed') setNotice('queuedSend')
      return
    }
    window.setTimeout(() => hostRef.current.send(), 0)
  }, [setPhase, stopRecognizer])

  const startCountdown = useCallback(() => {
    if (!['listening', 'review'].includes(phaseRef.current) || !autoSendRef.current) return
    setPhase('countdown')
    const started = Date.now()
    timers.current.countdown = window.setInterval(() => {
      const p = Math.min(1, (Date.now() - started) / COUNTDOWN_MS)
      setCountdown(p)
      if (p >= 1) {
        window.clearInterval(timers.current.countdown)
        submit()
      }
    }, 100)
  }, [setPhase, submit])

  const armSilence = useCallback(() => {
    window.clearTimeout(timers.current.silence)
    if (modeRef.current !== 'converse' || !autoSendRef.current) return
    timers.current.silence = window.setTimeout(startCountdown, SILENCE_MS)
  }, [startCountdown])

  const keepListening = useCallback(() => {
    if (phaseRef.current !== 'countdown' && phaseRef.current !== 'review') return
    window.clearInterval(timers.current.countdown)
    setCountdown(0)
    if (sourceRef.current === 'speech-openai') {
      startRef.current('converse')
      return
    }
    setPhase('listening')
    armSilence()
  }, [armSilence, setPhase])

  const startListening = useCallback(
    (m: Exclude<VoiceMode, 'off'>, existing = hostRef.current.getText().trim()) => {
      stopRecognizer()
      const lang = hostRef.current.language
      baseRef.current = existing ? `${existing} ` : ''
      spokenRef.current = ''
      setNotice((n) => (aboutPlayback(n) ? n : undefined))
      const rec: Recognizer = createRecognizer(pickRecognitionSource(), speechLang(lang), lang, {
        onText: (text, final) => {
          if (recRef.current !== rec) return
          const first = spokenRef.current === ''
          spokenRef.current = text
          setNotice((n) => (n === 'bargeIn' ? undefined : n))
          hostRef.current.setText(baseRef.current + text)
          hostRef.current.onSource(rec.source)
          if (phaseRef.current === 'countdown') keepListening()
          if (first && recRef.current === rec) {
            timers.current.max = window.setTimeout(() => {
              if (modeRef.current === 'converse') submit()
              else {
                stopRecognizer()
                setPhase('idle')
              }
            }, MAX_UTTERANCE_MS)
          }
          if (modeRef.current === 'converse') {
            window.clearTimeout(timers.current.hint)
            if (rec.source === 'speech-openai') {
              if (final) {
                setPhase('review')
                startCountdown()
              }
            } else {
              armSilence()
            }
          }
        },
        onEnd: () => {
          if (recRef.current !== rec) return
          recRef.current = undefined
          if (phaseRef.current === 'transcribing') setPhase('idle')
          else if (modeRef.current === 'dictate' && phaseRef.current === 'listening') setPhase('idle')
          // 瀏覽器辨識無法自動重啟時會直接結束：語音對話回到暫停，才會出現「說話」（#1025 review）
          else if (modeRef.current === 'converse' && phaseRef.current === 'listening') setPhase('idle')
        },
        onError: (kind) => {
          if (recRef.current !== rec) return
          if (kind === 'fallback') {
            recRef.current = undefined

            window.setTimeout(() => {
              if (recRef.current !== undefined) return
              if (modeRef.current !== m || phaseRef.current !== 'listening') return

              startRef.current(m)
            }, 0)
            return
          }
          stopRecognizer()
          setPhase('idle')
          setNotice(kind)
          if (kind === 'permission' || kind === 'device' || kind === 'unavailable') {
            setMode('off')
            monitorRef.current?.close()
            monitorRef.current = undefined
          }
        },
      })
      recRef.current = rec
      sourceRef.current = rec.source
      setManualFinish(rec_isOpenAi(rec))
      setPhase('listening')
      setMode(m)
      timers.current.hint = window.setTimeout(() => setNotice((n) => (n === 'speechFailed' ? n : 'hint')), HINT_AFTER_MS)
      rec.start()
    },
    [armSilence, keepListening, setMode, setPhase, startCountdown, stopRecognizer, submit],
  )

  useEffect(() => {
    startRef.current = startListening
  }, [startListening])

  const speakReply = useCallback(
    async (play: (onStart: (path: PlaybackPath) => void) => Promise<boolean>) => {
      stopRecognizer()
      setPhase('speaking')
      setNotice((n) => (aboutPlayback(n) ? undefined : n))
      bargedInRef.current = false
      replyAbandonedRef.current = false
      const turn = ++speakTurnRef.current
      const monitor = modeRef.current === 'converse' ? ensureMonitor() : undefined
      try {
        await play((path) => {
          if (turn === speakTurnRef.current && monitor === monitorRef.current) monitor?.start(path)
        })
      } catch {
        setNotice('speechFailed')
      }
      if (turn !== speakTurnRef.current) return
      replyStreamRef.current = undefined
      monitor?.stop()
      if (modeRef.current !== 'converse') {
        setPhase('idle')
        return
      }
      if (replyAbandonedRef.current) {
        setPhase('waiting')
        return
      }
      startListening('converse')
      if (bargedInRef.current) setNotice('bargeIn')
    },
    [ensureMonitor, setPhase, startListening, stopRecognizer],
  )

  const feedReply = useCallback(
    (r: VoiceReply) => {
      let stream = replyStreamRef.current
      if (stream?.id !== r.id) {
        const ours = modeRef.current === 'converse' && phaseRef.current === 'waiting'
        if (!ours || handledReplyRef.current === r.id || r.status === 'failed') return
        handledReplyRef.current = r.id
        stream = { id: r.id, take: createSentenceSplitter(speechLang(hostRef.current.language)) }
        replyStreamRef.current = stream
      }
      if (r.status === 'failed') {
        replyStreamRef.current = undefined
        if (stream.speech) {
          replyAbandonedRef.current = true
          speakerRef.current?.stop()
        }
        return
      }
      const complete = r.status === 'complete'
      const sentences = stream.take(r.text, complete)
      if (sentences.length > 0 && !stream.speech) {
        const opening = stream
        void speakReply((onStart) => {
          opening.speech = ensureSpeaker().open(onStart)
          return opening.speech.finished
        })
      }
      for (const sentence of sentences) stream.speech?.say(sentence)
      if (complete) {
        stream.speech?.end()
        replyStreamRef.current = undefined
      }
    },
    [ensureSpeaker, speakReply],
  )

  const settleQueuedSend = useCallback((r: VoiceReply) => {
    handledReplyRef.current = r.id
    if (r.status === 'failed') {
      setNotice('queuedSend')
      return
    }
    setNotice((n) => (n === 'queuedSend' ? undefined : n))
    if (r.status === 'complete') {
      pendingSendRef.current = false
      window.setTimeout(() => hostRef.current.send(), 0)
    }
  }, [])

  useEffect(() => {
    replyRef.current = reply
    lastReplyRef.current = reply?.status === 'complete' ? reply : undefined
    if (!reply) return
    if (pendingSendRef.current) settleQueuedSend(reply)
    else feedReply(reply)
  }, [feedReply, reply, settleQueuedSend])

  const stopAll = useCallback(() => {
    stopRecognizer()
    pendingSendRef.current = false
    replyStreamRef.current = undefined
    speakerRef.current?.stop()
    monitorRef.current?.close()
    monitorRef.current = undefined
    setMode('off')
    setPhase('idle')
    setNotice(undefined)
  }, [setMode, setPhase, stopRecognizer])

  const stopDictationForEdit = useCallback(() => {
    if (modeRef.current !== 'dictate' || phaseRef.current !== 'listening') return

    stopRecognizer()
    setPhase('idle')
  }, [setPhase, stopRecognizer])

  useEffect(
    () => () => {
      modeRef.current = 'off'
      speakTurnRef.current += 1
      recRef.current?.stop()
      speakerRef.current?.stop()
      monitorRef.current?.close()
      monitorRef.current = undefined
      clearAllTimers(timers.current)
    },
    [],
  )

  // 開麥克風前先停掉訊息重播並作廢它的後續：不然重播的聲音會被辨識進草稿，播完時 speakReply 還會改掉正在聆聽的狀態（#1025）
  function cancelPlayback() {
    ++speakTurnRef.current
    speakerRef.current?.stop()
  }

  return {
    mode,
    phase,
    notice,
    countdown,
    autoSend,
    manualFinish,
    audioStatus,
    stopDictationForEdit,
    onComposerSend() {
      // 瀏覽器會累積同一次辨識的所有結果。換一個辨識器，舊回呼就會被 recRef 擋下。
      if (modeRef.current === 'dictate' && recRef.current?.source === 'speech-browser') {
        startListening('dictate', '')
      }
    },
    toggleDictate() {
      if (mode === 'dictate' && phase === 'listening') {
        if (rec_isOpenAi(recRef.current)) {
          setPhase('transcribing')
          clearTimers()
          recRef.current?.stop()
          return
        }
        stopRecognizer()
        setPhase('idle')
        return
      }
      if (mode === 'converse') {
        speakerRef.current?.stop()
        if (phaseRef.current !== 'speaking') startListening('converse')
        return
      }
      cancelPlayback()
      startListening('dictate')
    },
    toggleConverse() {
      if (mode === 'converse') {
        stopAll()
        return
      }
      stopRecognizer()
      cancelPlayback()
      setMode('converse')
      // 這裡還在點擊事件內：之後 AI 開始說話時已經沒有使用者手勢了
      ensureMonitor().unlock()
      handledReplyRef.current = replyRef.current?.id
      startListening('converse')
    },
    sendNow() {
      if (rec_isOpenAi(recRef.current) && phaseRef.current === 'listening') {
        setPhase('transcribing')
        clearTimers()
        recRef.current?.stop()
        return
      }
      submit()
    },
    keepListening,
    stopSpeaking() {
      speakerRef.current?.stop()
    },
    replay() {
      const r = lastReplyRef.current
      if (r) void speakReply((onStart) => ensureSpeaker().speak(r.text, onStart))
    },
    /** 重播任一則蘇格拉底訊息（訊息旁的小喇叭，#1025）。 */
    replayText(text: string) {
      void speakReply((onStart) => ensureSpeaker().speak(text, onStart))
    },
    setAutoSend(on: boolean) {
      autoSendRef.current = on
      setAutoSendState(on)
      saveAutoSend(on)
      if (!on) {
        window.clearTimeout(timers.current.silence)
        if (phaseRef.current === 'countdown') keepListening()
      } else if (phaseRef.current === 'listening') armSilence()
    },
    dismissNotice: () => setNotice(undefined),
  }
}

function rec_isOpenAi(rec: Recognizer | undefined): boolean {
  return rec?.source === 'speech-openai'
}
