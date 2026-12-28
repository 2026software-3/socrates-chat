export type VoiceTurn = {
  push: (text: string) => void
  end: () => void
  fail: () => void
}

export type VoiceTurns = {
  begin: () => VoiceTurn
  take: () => AsyncIterable<string> | undefined
}

export function createVoiceTurns(): VoiceTurns {
  let waiting: AsyncIterable<string> | undefined
  return {
    begin() {
      const queue: string[] = []
      let ended = false
      let failed = false
      let wake: (() => void) | undefined
      const notify = () => {
        wake?.()
        wake = undefined
      }
      waiting = {
        async *[Symbol.asyncIterator]() {
          for (;;) {
            const text = queue.shift()
            if (text !== undefined) yield text
            else if (failed) throw new Error('voice turn failed')
            else if (ended) return
            else await new Promise<void>((resolve) => (wake = resolve))
          }
        },
      }
      return {
        push(text) {
          if (ended) return
          queue.push(text)
          notify()
        },
        end() {
          ended = true
          notify()
        },
        fail() {
          if (ended) return
          ended = true
          failed = true
          notify()
        },
      }
    },
    take() {
      const turn = waiting
      waiting = undefined
      return turn
    },
  }
}
