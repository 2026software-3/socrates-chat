import { markAiUsageStale } from '@/lib/ai-usage-events'
import { MicrophoneError, openMicrophone, type Microphone } from '@/features/chat/voice/audio/microphone'
import { api, ApiError, apiErrorFrom } from '@/lib/api'

export type RecognitionSource = 'speech-browser' | 'speech-openai'

export type RecognizerEvents = {
  onText: (text: string, final: boolean) => void
  onEnd: () => void
  onError: (kind: RecognizerError) => void
}

export type RecognizerError = 'permission' | 'fallback' | 'device' | 'unavailable' | 'failed'

export type Recognizer = {
  source: RecognitionSource
  start: () => void
  stop: () => void
}

// lib.dom 沒有 SpeechRecognition 本體

type BrowserRecognition = {
  lang: string
  continuous: boolean
  interimResults: boolean
  onresult: ((e: SpeechRecognitionEvent) => void) | null
  onerror: ((e: SpeechRecognitionErrorEvent) => void) | null
  onend: (() => void) | null
  start: () => void
  stop: () => void
  abort: () => void
}
type BrowserRecognitionCtor = new () => BrowserRecognition

export function browserRecognitionCtor(): BrowserRecognitionCtor | undefined {
  const w = window as unknown as {
    SpeechRecognition?: BrowserRecognitionCtor
    webkitSpeechRecognition?: BrowserRecognitionCtor
  }
  return w.SpeechRecognition ?? w.webkitSpeechRecognition
}

const FALLBACK_KEY = 'voice.useOpenAi'

function fallbackLatched(): boolean {
  try {
    return sessionStorage.getItem(FALLBACK_KEY) === '1'
  } catch {
    return false
  }
}

export function latchOpenAiFallback() {
  try {
    sessionStorage.setItem(FALLBACK_KEY, '1')
  } catch {
  }
}

export function pickRecognitionSource(): RecognitionSource {
  return browserRecognitionCtor() && !fallbackLatched() ? 'speech-browser' : 'speech-openai'
}

export function createBrowserRecognizer(lang: string, ev: RecognizerEvents): Recognizer {
  const Ctor = browserRecognitionCtor()
  let rec: BrowserRecognition | undefined
  let stopped = false
  let committed = ''

  function begin() {
    if (!Ctor) {
      ev.onError('fallback')
      return
    }
    rec = new Ctor()
    rec.lang = lang
    rec.continuous = true
    rec.interimResults = true
    committed = ''
    rec.onresult = (e) => {
      let interim = ''
      let finals = ''
      for (let i = 0; i < e.results.length; i++) {
        const result = e.results[i]
        const transcript = result?.[0]?.transcript
        if (!result || transcript === undefined) continue
        if (result.isFinal) finals += transcript
        else interim += transcript
      }
      committed = finals
      ev.onText(finals + interim, interim === '')
    }
    rec.onerror = (e) => {
      switch (e.error) {
        case 'network':
        case 'service-not-allowed':
        case 'language-not-supported':
          stopped = true
          latchOpenAiFallback()
          ev.onError('fallback')
          break
        case 'not-allowed':
          stopped = true
          ev.onError('permission')
          break
        case 'no-speech':
        case 'aborted':
          break
        default:
          stopped = true
          ev.onError('failed')
      }
    }
    rec.onend = () => {
      // 部分瀏覽器在靜音後會自行結束辨識：還沒要停就自動重新開始，避免打斷學生思考
      if (!stopped) {
        try {
          begin()
          rec?.start()
        } catch {
          stopped = true
          ev.onEnd()
        }
        return
      }
      ev.onEnd()
    }
  }

  return {
    source: 'speech-browser',
    start() {
      stopped = false
      begin()
      try {
        rec?.start()
      } catch {
        stopped = true
        ev.onError('failed')
      }
    },
    stop() {
      stopped = true
      if (committed === '') {
        rec?.abort()
      } else {
        rec?.stop()
      }
    },
  }
}

export async function transcribeViaBackend(blob: Blob, conversationLang: string): Promise<string> {
  let res: Response
  try {
    res = await api.requestResponse(`/api/voice/transcribe?language=${encodeURIComponent(conversationLang)}`, {
      method: 'POST',
      headers: { 'Content-Type': blob.type || 'audio/webm', Accept: 'application/json' },
      body: blob,
    })
  } finally {
    markAiUsageStale()
  }
  if (!res.ok) throw await apiErrorFrom(res)
  const data = (await res.json()) as { text?: string }
  return (data.text ?? '').trim()
}

function recorderMime(): string | undefined {
  if (typeof MediaRecorder === 'undefined') return undefined
  return ['audio/webm;codecs=opus', 'audio/webm', 'audio/mp4', 'audio/ogg'].find((m) => MediaRecorder.isTypeSupported?.(m))
}

function microphoneFailure(e: unknown): RecognizerError | undefined {
  if (!(e instanceof MicrophoneError)) return 'failed'
  switch (e.kind) {
    case 'aborted':
      return undefined
    case 'permission':
      return 'permission'
    case 'no-device':
    case 'busy':
      return 'device'
    case 'unsupported':
      return 'unavailable'
    case 'failed':
      return 'failed'
  }
}

export function createOpenAiRecognizer(conversationLang: string, ev: RecognizerEvents): Recognizer {
  let recorder: MediaRecorder | undefined
  let mic: Microphone | undefined
  let chunks: Blob[] = []
  let cancelled = false
  const opening = new AbortController()

  function release() {
    mic?.close()
    mic = undefined
  }

  return {
    source: 'speech-openai',
    start() {
      cancelled = false
      chunks = []
      if (typeof MediaRecorder === 'undefined') {
        ev.onError('unavailable')
        return
      }
      openMicrophone({
        signal: opening.signal,
        onEnded() {
          cancelled = true
          ev.onError('device')
          if (recorder?.state !== 'inactive') recorder?.stop()
        },
      })
        .then((opened) => {
          mic = opened
          const mime = recorderMime()
          recorder = new MediaRecorder(opened.stream, mime ? { mimeType: mime } : undefined)
          recorder.ondataavailable = (e) => {
            if (e.data.size > 0) chunks.push(e.data)
          }
          recorder.onstop = () => {
            release()
            const blob = new Blob(chunks, { type: recorder?.mimeType || mime || 'audio/webm' })
            chunks = []
            if (cancelled || blob.size === 0) {
              ev.onEnd()
              return
            }
            transcribeViaBackend(blob, conversationLang)
              .then((text) => {
                if (text) ev.onText(text, true)
              })
              .catch((e: unknown) => {
                ev.onError(e instanceof ApiError && e.code === 'voice_unavailable' ? 'unavailable' : 'failed')
              })
              .finally(() => ev.onEnd())
          }
          recorder.start()
        })
        .catch((e: unknown) => {
          release()
          const kind = microphoneFailure(e)
          if (kind) ev.onError(kind)
        })
    },
    stop() {
      if (recorder && recorder.state !== 'inactive') {
        recorder.stop()
      } else {
        cancelled = true
        opening.abort()
        release()
        ev.onEnd()
      }
    },
  }
}

export function createRecognizer(source: RecognitionSource, speech: string, conversationLang: string, ev: RecognizerEvents): Recognizer {
  return source === 'speech-browser' ? createBrowserRecognizer(speech, ev) : createOpenAiRecognizer(conversationLang, ev)
}
