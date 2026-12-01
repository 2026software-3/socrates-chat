import type { PlaybackPath } from '@/features/chat/voice/audio/barge-in'
import { createPlaybackQueue } from '@/features/chat/voice/audio/playback-queue'
import { BACKEND_SPEECH_MAX_REQUESTS } from '@/features/chat/voice/config'
import { markAiUsageStale } from '@/lib/ai-usage-events'
import { isAbortError } from '@/lib/api'

export type SpeechTurn = {
  say: (text: string) => boolean
  end: () => void
  finished: Promise<boolean>
}

export type Speaker = {
  open: (onStart?: (path: PlaybackPath) => void) => SpeechTurn
  speak: (text: string, onStart?: (path: PlaybackPath) => void) => Promise<boolean>
  stop: () => void
}

function findVoice(voices: SpeechSynthesisVoice[], lang: string): SpeechSynthesisVoice | undefined {
  const norm = (l: string) => l.replace('_', '-').toLowerCase()
  const exact = voices.find((v) => norm(v.lang) === norm(lang))
  if (exact) return exact
  const base = norm(lang).split('-')[0]
  return voices.find((v) => norm(v.lang).split('-')[0] === base)
}

/** 語音清單常常是非同步載入的：空的時候最多等一下 `voiceschanged`。 */
async function loadVoices(synth: SpeechSynthesis): Promise<SpeechSynthesisVoice[]> {
  const now = synth.getVoices()
  if (now.length > 0) return now
  return new Promise((resolve) => {
    const done = () => {
      synth.removeEventListener?.('voiceschanged', done)
      resolve(synth.getVoices())
    }
    synth.addEventListener?.('voiceschanged', done)
    setTimeout(done, 500)
  })
}

export class SpeechUnavailableError extends Error {}

type Chunk = { text: string; onStart?: (path: PlaybackPath) => void }

export function createSpeaker(lang: string, conversationLang: string): Speaker {
  let usesBackend = false
  let backendRequestsThisTurn = 0
  let backendPacesBySentence = false
  const backendRequestsCapped = () => usesBackend && !backendPacesBySentence
  const onlyLastBackendRequestLeft = () => backendRequestsThisTurn >= BACKEND_SPEECH_MAX_REQUESTS - 1

  async function speakWithBrowser({ text, onStart }: Chunk, signal: AbortSignal): Promise<boolean> {
    const synth = typeof window !== 'undefined' ? window.speechSynthesis : undefined
    if (!synth || typeof SpeechSynthesisUtterance === 'undefined') return false
    const voice = findVoice(await loadVoices(synth), lang)
    if (!voice) return false
    if (signal.aborted) return true
    await new Promise<void>((resolve) => {
      const u = new SpeechSynthesisUtterance(text)
      u.voice = voice
      u.lang = voice.lang
      const onAbort = () => synth.cancel()
      const done = () => {
        signal.removeEventListener('abort', onAbort)
        resolve()
      }
      signal.addEventListener('abort', onAbort, { once: true })
      // 取消後才到的 start 事件不算開始發聲
      u.onstart = () => {
        if (!signal.aborted) onStart?.('synthesis')
      }
      u.onend = done
      u.onerror = done
      synth.speak(u)
    })
    return true
  }

  async function speakWithBackend({ text, onStart }: Chunk, signal: AbortSignal): Promise<void> {
    backendRequestsThisTurn += 1
    let url: string | undefined
    try {
      const res = await fetch('/api/voice/speech', {
        method: 'POST',
        credentials: 'same-origin',
        headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify({ text, language: conversationLang }),
        signal,
      }).finally(markAiUsageStale)
      if (!res.ok) throw new SpeechUnavailableError()
      backendPacesBySentence = res.headers.get('X-Speech-Pacing') === 'sentence'
      url = URL.createObjectURL(await res.blob())
      if (signal.aborted) return
      const src = url
      await new Promise<void>((resolve, reject) => {
        const audio = new Audio(src)
        signal.addEventListener(
          'abort',
          () => {
            audio.pause()
            resolve()
          },
          { once: true },
        )
        audio.onended = () => resolve()
        audio.onerror = () => reject(new SpeechUnavailableError())
        audio.play().then(() => {
          if (!signal.aborted) onStart?.('element')
        }, reject)
      })
    } catch (e) {
      if (signal.aborted || isAbortError(e)) return
      throw e instanceof SpeechUnavailableError ? e : new SpeechUnavailableError()
    } finally {
      if (url) URL.revokeObjectURL(url)
    }
  }

  const queue = createPlaybackQueue<Chunk>(
    async (chunk, signal) => {
      usesBackend = !(await speakWithBrowser(chunk, signal))
      if (usesBackend && !signal.aborted) await speakWithBackend(chunk, signal)
    },
    {
      merge: (chunk, next) => (backendRequestsCapped() ? { ...chunk, text: `${chunk.text} ${next.text}` } : undefined),
      hold: () => backendRequestsCapped() && onlyLastBackendRequestLeft(),
    },
  )
  let turn = 0

  function open(onStart?: (path: PlaybackPath) => void): SpeechTurn {
    const id = String(++turn)
    const outcome = queue.begin(id)
    backendRequestsThisTurn = 0
    let started = false
    const startOnce = (path: PlaybackPath) => {
      if (started) return
      started = true
      onStart?.(path)
    }
    return {
      say: (text) => queue.enqueue(id, { text, onStart: startOnce }),
      end: () => void queue.finish(id),
      finished: outcome.then((o) => o === 'finished'),
    }
  }

  return {
    open,
    speak(text, onStart) {
      const speech = open(onStart)
      speech.say(text)
      speech.end()
      return speech.finished
    },
    stop() {
      queue.interrupt()
    },
  }
}
