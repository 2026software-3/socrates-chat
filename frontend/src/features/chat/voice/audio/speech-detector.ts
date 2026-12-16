export type DetectorConfig = {
  calibrationMs: number
  marginDb: number
  minVoicedMs: number
}

export type DetectorFrame = { samples: Float32Array; sampleRate: number }

const AMBIENT_WINDOW_MS = 3000
const AMBIENT_SUSTAIN_MS = 300
const MIN_SPEECH_LEVEL_DB = -50
const SILENCE_DB = -120
const MIN_PERIODICITY = 0.5
const ANALYSIS_RATE = 8000
const MIN_F0 = 90
const MAX_F0 = 400
const AMBIENT_PITCH_EXTRA_MARGIN_DB = 8
const PITCH_TOLERANCE = 1.15

type Analysis = { levelDb: number; periodicity: number; f0: number }

function downsampleAndCenter({ samples, sampleRate }: DetectorFrame): { x: Float32Array; rate: number } {
  const factor = Math.max(1, Math.floor(sampleRate / ANALYSIS_RATE))
  const n = Math.floor(samples.length / factor)
  const x = new Float32Array(n)
  let mean = 0
  for (let i = 0; i < n; i++) {
    let sum = 0
    for (let j = 0; j < factor; j++) sum += samples[i * factor + j]
    x[i] = sum / factor
    mean += x[i]
  }
  mean /= n
  for (let i = 0; i < n; i++) x[i] -= mean
  return { x, rate: sampleRate / factor }
}

function strongestPeriod(x: Float32Array, rate: number): { periodicity: number; f0: number } {
  const n = x.length
  const minLag = Math.floor(rate / MAX_F0)
  const maxLag = Math.min(Math.ceil(rate / MIN_F0), n - 1)
  let periodicity = 0
  let bestLag = 0
  for (let lag = minLag; lag <= maxLag; lag++) {
    let cross = 0
    let a = 0
    let b = 0
    for (let i = 0; i + lag < n; i++) {
      cross += x[i] * x[i + lag]
      a += x[i] * x[i]
      b += x[i + lag] * x[i + lag]
    }
    const similarity = a > 0 && b > 0 ? cross / Math.sqrt(a * b) : 0
    if (similarity > periodicity) {
      periodicity = similarity
      bestLag = lag
    }
  }
  return { periodicity, f0: bestLag > 0 ? rate / bestLag : 0 }
}

function analyze(frame: DetectorFrame): Analysis {
  const { x, rate } = downsampleAndCenter(frame)
  let energy = 0
  for (const v of x) energy += v * v
  if (energy === 0) return { levelDb: SILENCE_DB, periodicity: 0, f0: 0 }
  return { levelDb: 10 * Math.log10(energy / x.length), ...strongestPeriod(x, rate) }
}

export type SpeechDetector = {
  push: (frame: DetectorFrame) => boolean
}

type PendingFrame = { at: number; db: number; f0: number; ms: number }

export function createSpeechDetector({ calibrationMs, marginDb, minVoicedMs }: DetectorConfig): SpeechDetector {
  const pendingWindowMs = 2 * minVoicedMs
  const ambientLevels: { at: number; db: number }[] = []
  const pendingSpeech: PendingFrame[] = []
  let elapsedMs = 0
  let pendingSpeechMs = 0
  let fired = false
  let ambientPeakDb = -Infinity
  let ambientLowestF0 = Infinity
  let ambientHighestF0 = 0

  const learnAmbient = ({ at, db, f0, ms }: PendingFrame) => {
    ambientLevels.push({ at, db })
    while (ambientLevels[0].at < elapsedMs - AMBIENT_WINDOW_MS) ambientLevels.shift()
    const loudestFirst = ambientLevels.map((l) => l.db).sort((a, b) => b - a)
    const sustainedDb = loudestFirst[Math.min(Math.ceil(AMBIENT_SUSTAIN_MS / ms), loudestFirst.length) - 1]
    ambientPeakDb = Math.max(ambientPeakDb, sustainedDb)
    if (f0 > 0 && db >= MIN_SPEECH_LEVEL_DB) {
      ambientLowestF0 = Math.min(ambientLowestF0, f0)
      ambientHighestF0 = Math.max(ambientHighestF0, f0)
    }
  }
  const isAmbientPitch = (f0: number) => f0 * PITCH_TOLERANCE >= ambientLowestF0 && f0 <= ambientHighestF0 * PITCH_TOLERANCE
  const settleExpiredPendingAsAmbient = () => {
    while (pendingSpeech.length > 0 && pendingSpeech[0].at < elapsedMs - pendingWindowMs) {
      const expired = pendingSpeech.shift()
      if (expired) {
        pendingSpeechMs -= expired.ms
        learnAmbient(expired)
      }
    }
  }
  const standsOutFromAmbient = ({ db, f0 }: PendingFrame) => {
    const margin = marginDb + (isAmbientPitch(f0) ? AMBIENT_PITCH_EXTRA_MARGIN_DB : 0)
    return db >= Math.max(ambientPeakDb + margin, MIN_SPEECH_LEVEL_DB)
  }

  return {
    push(frame) {
      if (fired) return false
      const ms = (frame.samples.length / frame.sampleRate) * 1000
      elapsedMs += ms
      const { levelDb, periodicity, f0: rawF0 } = analyze(frame)
      const voiced = periodicity >= MIN_PERIODICITY
      const current: PendingFrame = { at: elapsedMs, db: levelDb, f0: voiced ? rawF0 : 0, ms }
      const calibrating = elapsedMs <= calibrationMs
      if (calibrating) {
        learnAmbient(current)
        return false
      }

      settleExpiredPendingAsAmbient()
      if (!voiced || !standsOutFromAmbient(current)) {
        learnAmbient(current)
        return false
      }
      pendingSpeech.push(current)
      pendingSpeechMs += ms
      fired = pendingSpeechMs >= minVoicedMs
      return fired
    },
  }
}
