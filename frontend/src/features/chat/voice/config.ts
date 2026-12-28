const SPEECH_LANG: Record<string, string> = {
  'zh-TW': 'zh-TW',
  en: 'en-US',
  es: 'es-ES',
}

export function speechLang(conversationLang: string): string {
  return SPEECH_LANG[conversationLang] ?? 'zh-TW'
}

export const SILENCE_MS = 3000
export const COUNTDOWN_MS = 3000
export const MAX_UTTERANCE_MS = 60_000
export const HINT_AFTER_MS = 30_000

export const BACKEND_SPEECH_MAX_REQUESTS = 3

export const BARGE_IN_FRAME_MS = 20

export type EchoRisk = 'low' | 'high'

export const BARGE_IN_DETECTOR: Record<EchoRisk, { calibrationMs: number; marginDb: number; minVoicedMs: number }> = {
  low: { calibrationMs: 600, marginDb: 8, minVoicedMs: 240 },
  high: { calibrationMs: 1000, marginDb: 14, minVoicedMs: 360 },
}

const AUTO_SEND_KEY = 'voice.autoSend'

function loadFlag(key: string, fallback: boolean): boolean {
  try {
    const stored = localStorage.getItem(key)
    return stored === null ? fallback : stored === 'true'
  } catch {
    return fallback
  }
}

function saveFlag(key: string, on: boolean) {
  try {
    localStorage.setItem(key, String(on))
  } catch {
  }
}

export const loadAutoSend = () => loadFlag(AUTO_SEND_KEY, true)
export const saveAutoSend = (on: boolean) => saveFlag(AUTO_SEND_KEY, on)
