const START_LEAD_S = 0.1

type Scheduled = { source: AudioBufferSourceNode; start: number; duration: number }

export type PcmPlayer = {
  push: (samples: Int16Array) => void
  clear: () => void
  busy: () => boolean
  playedMs: () => number
}

export function createPcmPlayer(ctx: AudioContext, sampleRate: number, onIdle: () => void): PcmPlayer {
  let scheduled: Scheduled[] = []
  let playing = 0
  let nextStart = 0

  return {
    push(samples) {
      const floats = Float32Array.from(samples, (s) => s / 32768)
      const buffer = ctx.createBuffer(1, floats.length, sampleRate)
      buffer.copyToChannel(floats, 0)
      const source = ctx.createBufferSource()
      source.buffer = buffer
      source.connect(ctx.destination)
      const start = Math.max(nextStart, ctx.currentTime + START_LEAD_S)
      nextStart = start + buffer.duration
      source.onended = () => {
        source.disconnect()
        playing -= 1
        if (playing === 0) onIdle()
      }
      playing += 1
      scheduled.push({ source, start, duration: buffer.duration })
      source.start(start)
    },
    clear() {
      for (const { source } of scheduled) {
        source.onended = null
        source.stop()
        source.disconnect()
      }
      scheduled = []
      playing = 0
      nextStart = 0
    },
    busy: () => playing > 0,
    playedMs() {
      const now = ctx.currentTime
      const seconds = scheduled.reduce((sum, c) => sum + Math.min(Math.max(now - c.start, 0), c.duration), 0)
      return seconds * 1000
    },
  }
}
