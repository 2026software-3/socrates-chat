import { isAbortError, isApiError } from '@/lib/api'

export type PollNext = 'done' | 'poll' | 'poll-limited'

export type PollSpec<T> = {
  fetch: (signal: AbortSignal) => Promise<T>
  next: (data: T) => PollNext
  intervalMs: number
  maxMs: number
  retryTransient?: boolean
}

export type PollState<T> = {
  data: T | undefined
  error: unknown
  timedOut: boolean
  polling: boolean
}

const IDLE: PollState<never> = { data: undefined, error: undefined, timedOut: false, polling: false }

type Entry = {
  state: PollState<unknown>
  spec: PollSpec<unknown>
  retryNow?: () => void
  ctrl?: AbortController
  timer?: ReturnType<typeof setTimeout>
}

export class PollStore {
  private entries = new Map<string, Entry>()
  private listeners = new Set<() => void>()

  subscribe = (listener: () => void) => {
    this.listeners.add(listener)
    return () => {
      this.listeners.delete(listener)
    }
  }

  get<T>(key: string | null): PollState<T> {
    return ((key !== null && this.entries.get(key)?.state) || IDLE) as PollState<T>
  }

  pollingKeys(): string[] {
    return [...this.entries].filter(([, e]) => e.state.polling).map(([k]) => k)
  }

  watch<T>(key: string, spec: PollSpec<T>, { refresh = false }: { refresh?: boolean } = {}) {
    const existing = this.entries.get(key)
    if (existing) {
      existing.spec = spec as PollSpec<unknown>
      if (existing.state.polling || !refresh) return
      this.run(existing)
      return
    }
    const entry: Entry = { state: IDLE, spec: spec as PollSpec<unknown> }
    this.entries.set(key, entry)
    this.run(entry)
  }

  restart<T>(key: string, { data, spec, keep = false }: { data?: T; spec?: PollSpec<T>; keep?: boolean } = {}) {
    const entry = this.entries.get(key)
    if (!entry) return
    if (spec) entry.spec = spec as PollSpec<unknown>
    this.run(entry, data !== undefined ? { data } : keep ? undefined : { data: undefined })
  }

  resumeInterrupted() {
    for (const entry of this.entries.values()) entry.retryNow?.()
  }

  dispose() {
    for (const entry of this.entries.values()) this.halt(entry)
    this.entries.clear()
    this.emit()
  }

  private halt(entry: Entry) {
    entry.retryNow = undefined
    entry.ctrl?.abort()
    clearTimeout(entry.timer)
  }

  private set(entry: Entry, patch: Partial<PollState<unknown>>) {
    entry.state = { ...entry.state, ...patch }
    this.emit()
  }

  private emit() {
    for (const l of [...this.listeners]) l()
  }

  private run(entry: Entry, seed?: { data: unknown }) {
    this.halt(entry)
    const ctrl = new AbortController()
    entry.ctrl = ctrl
    const startedAt = Date.now()
    let failures = 0
    this.set(entry, { data: seed ? seed.data : entry.state.data, error: undefined, timedOut: false, polling: true })

    const tick = async () => {
      entry.retryNow = undefined
      const { spec } = entry
      try {
        const data = await spec.fetch(ctrl.signal)
        if (ctrl.signal.aborted) return
        failures = 0
        const next = spec.next(data)
        if (next === 'done') this.set(entry, { data, error: undefined, polling: false })
        else if (next === 'poll-limited' && Date.now() - startedAt >= spec.maxMs) {
          this.set(entry, { data, error: undefined, polling: false, timedOut: true })
        } else {
          this.set(entry, { data, error: undefined })
          entry.timer = setTimeout(() => void tick(), spec.intervalMs)
        }
      } catch (e) {
        if (ctrl.signal.aborted || isAbortError(e)) return
        if (spec.retryTransient && isApiError(e) && (e.status === 0 || e.status === 408 || e.status === 429 || e.status >= 500)) {
          if (Date.now() - startedAt >= spec.maxMs) {
            this.set(entry, { error: e, polling: false, timedOut: true })
            return
          }
          const delay = Math.min(spec.intervalMs * 2 ** failures++, 30_000)
          const remaining = spec.maxMs - (Date.now() - startedAt)
          entry.retryNow = () => {
            clearTimeout(entry.timer)
            void tick()
          }
          entry.timer = setTimeout(() => void tick(), Math.min(delay, remaining))
          this.set(entry, { error: e })
          return
        }
        this.set(entry, { error: e, polling: false })
      }
    }
    void tick()
  }
}
