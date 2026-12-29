export type PlaybackOutcome = 'finished' | 'interrupted'

export type PlayChunk<C> = (chunk: C, signal: AbortSignal) => Promise<void>

export type PlaybackQueueOptions<C> = {
  merge?: (chunk: C, next: C) => C | undefined
  hold?: () => boolean
}

export type PlaybackQueue<C> = {
  begin: (responseId: string) => Promise<PlaybackOutcome>
  enqueue: (responseId: string, chunk: C) => boolean
  finish: (responseId: string) => Promise<PlaybackOutcome>
  interrupt: () => void
}

type Turn<C> = {
  id: string
  chunks: C[]
  closed: boolean
  pumping: boolean
  ctrl: AbortController
  outcome: Promise<PlaybackOutcome>
  settle: (o: PlaybackOutcome) => void
  fail: (e: unknown) => void
}

export function createPlaybackQueue<C>(play: PlayChunk<C>, { merge, hold }: PlaybackQueueOptions<C> = {}): PlaybackQueue<C> {
  let current: Turn<C> | undefined

  function nextChunk(chunks: C[]): C {
    let chunk = chunks.shift() as C
    while (merge && chunks.length > 0) {
      // The length check guarantees the next element in the queue.
      const merged = merge(chunk, chunks[0]!)
      if (merged === undefined) break
      chunk = merged
      chunks.shift()
    }
    return chunk
  }

  async function pump(turn: Turn<C>) {
    if (turn.pumping) return
    turn.pumping = true
    try {
      while (current === turn && turn.chunks.length > 0 && (turn.closed || !hold?.())) {
        await play(nextChunk(turn.chunks), turn.ctrl.signal)
      }
    } catch (e) {
      if (current === turn) {
        current = undefined
        turn.fail(e)
      }
      return
    } finally {
      turn.pumping = false
    }
    if (current === turn && turn.closed) {
      current = undefined
      turn.settle('finished')
    }
  }

  function interrupt() {
    const turn = current
    if (!turn) return
    current = undefined
    turn.chunks.length = 0
    turn.ctrl.abort()
    turn.settle('interrupted')
  }

  return {
    begin(responseId) {
      interrupt()
      let settle: Turn<C>['settle'] = () => {}
      let fail: Turn<C>['fail'] = () => {}
      const outcome = new Promise<PlaybackOutcome>((resolve, reject) => {
        settle = resolve
        fail = reject
      })
      // 沒有人等結局就失敗時，不要變成 unhandled rejection
      outcome.catch(() => {})
      current = { id: responseId, chunks: [], closed: false, pumping: false, ctrl: new AbortController(), outcome, settle, fail }
      return outcome
    },
    enqueue(responseId, chunk) {
      if (current?.id !== responseId) return false
      current.chunks.push(chunk)
      void pump(current)
      return true
    },
    finish(responseId) {
      const turn = current
      if (turn?.id !== responseId) return Promise.resolve('interrupted')
      turn.closed = true
      if (turn.chunks.length === 0 && !turn.pumping) {
        current = undefined
        turn.settle('finished')
      } else {
        void pump(turn)
      }
      return turn.outcome
    },
    interrupt,
  }
}
