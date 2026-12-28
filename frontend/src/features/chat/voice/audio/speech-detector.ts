export type DetectorConfig = {
  calibrationMs: number
  marginDb: number
  minVoicedMs: number
}

export type DetectorFrame = { samples: Float32Array; sampleRate: number }

const LEVEL_WINDOW_MS = 3000
const SUSTAINED_MS = 300
const MIN_LEVEL_DB = -50
const SILENCE_DB = -120
const MIN_PERIODICITY = 0.5
const ANALYSIS_RATE = 8000
const MIN_F0 = 90
const MAX_F0 = 400
const PITCH_MARGIN_DB = 8
const PITCH_TOLERANCE = 1.15

type Analysis = { levelDb: number; periodicity: number; f0: number }

function analyze({ samples, sampleRate }: DetectorFrame): Analysis {
  const factor = Math.max(1, Math.floor(sampleRate / ANALYSIS_RATE))
  const n = Math.floor(samples.length / factor)
  const x = new Float32Array(n)
  // The sample and frame indices below are bounded by the typed-array lengths.
  let mean = 0
  for (let i = 0; i < n; i++) {
    let sum = 0
    for (let j = 0; j < factor; j++) sum += samples[i * factor + j]!
    x[i] = sum / factor
    mean += x[i]!
  }
  mean /= n
  let energy = 0
  for (let i = 0; i < n; i++) {
    x[i] = x[i]! - mean
    const centered = x[i]!
    energy += centered * centered
  }
  if (energy === 0) return { levelDb: SILENCE_DB, periodicity: 0, f0: 0 }
  const levelDb = 10 * Math.log10(energy / n)

  const rate = sampleRate / factor
  const minLag = Math.floor(rate / MAX_F0)
  const maxLag = Math.min(Math.ceil(rate / MIN_F0), n - 1)
  let periodicity = 0
  let bestLag = 0
  for (let lag = minLag; lag <= maxLag; lag++) {
    let cross = 0
    let a = 0
    let b = 0
    for (let i = 0; i + lag < n; i++) {
      const current = x[i]!
      const delayed = x[i + lag]!
      cross += current * delayed
      a += current * current
      b += delayed * delayed
    }
    const similarity = a > 0 && b > 0 ? cross / Math.sqrt(a * b) : 0
    if (similarity > periodicity) {
      periodicity = similarity
      bestLag = lag
    }
  }
  return { levelDb, periodicity, f0: bestLag > 0 ? rate / bestLag : 0 }
}

export type SpeechDetector = {
  push: (frame: DetectorFrame) => boolean
}

export function createSpeechDetector({ calibrationMs, marginDb, minVoicedMs }: DetectorConfig): SpeechDetector {
  const levels: { at: number; db: number }[] = []
  const candidates: { at: number; db: number; f0: number; ms: number }[] = []
  let elapsedMs = 0
  let candidateMs = 0
  let fired = false
  let ambientDb = -Infinity
  let lowestF0 = Infinity
  let highestF0 = 0

  const remember = (at: number, db: number, f0: number, frameMs: number) => {
    levels.push({ at, db })
    for (let oldest = levels[0]; oldest && oldest.at < elapsedMs - LEVEL_WINDOW_MS; oldest = levels[0]) {
      levels.shift()
    }
    const sorted = levels.map((l) => l.db).sort((a, b) => b - a)
    const sustained = sorted[Math.min(Math.ceil(SUSTAINED_MS / frameMs), sorted.length) - 1]
    if (sustained !== undefined) ambientDb = Math.max(ambientDb, sustained)
    if (f0 > 0 && db >= MIN_LEVEL_DB) {
      lowestF0 = Math.min(lowestF0, f0)
      highestF0 = Math.max(highestF0, f0)
    }
  }
  const pitchHeardBefore = (f0: number) => f0 * PITCH_TOLERANCE >= lowestF0 && f0 <= highestF0 * PITCH_TOLERANCE

  return {
    push(frame) {
      if (fired) return false
      const frameMs = (frame.samples.length / frame.sampleRate) * 1000
      elapsedMs += frameMs
      const { levelDb, periodicity, f0: rawF0 } = analyze(frame)
      const voiced = periodicity >= MIN_PERIODICITY
      const f0 = voiced ? rawF0 : 0
      if (elapsedMs <= calibrationMs) {
        remember(elapsedMs, levelDb, f0, frameMs)
        return false
      }

      for (let first = candidates[0]; first && first.at < elapsedMs - 2 * minVoicedMs; first = candidates[0]) {
        const old = candidates.shift()
        if (old) {
          candidateMs -= old.ms
          remember(old.at, old.db, old.f0, old.ms)
        }
      }

      const margin = marginDb + (pitchHeardBefore(f0) ? PITCH_MARGIN_DB : 0)
      if (!voiced || levelDb < Math.max(ambientDb + margin, MIN_LEVEL_DB)) {
        remember(elapsedMs, levelDb, f0, frameMs)
        return false
      }
      candidates.push({ at: elapsedMs, db: levelDb, f0, ms: frameMs })
      candidateMs += frameMs
      fired = candidateMs >= minVoicedMs
      return fired
    },
  }
}
