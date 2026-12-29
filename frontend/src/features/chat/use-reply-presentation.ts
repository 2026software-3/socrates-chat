import { useEffect, useRef, useState } from 'react'
import { decodeHtmlEntities } from '@/lib/html-decode'

type InkBatch = { start: number; end: number; at: number }
const emptyBatches: readonly InkBatch[] = []

/** Keep rendering pace separate from the runtime so voice and saved replies use raw SSE text. */
export function useReplyPresentation(id: string | undefined, rawText: string, running: boolean, failed: boolean, animate: boolean) {
  const text = decodeHtmlEntities(rawText)
  const letters = Array.from(text)
  const cursor = useRef({ id, end: 0, batches: emptyBatches })
  const [display, setDisplay] = useState({ id, end: 0, batches: emptyBatches })
  const length = letters.length
  const targetLength = useRef(length)

  useEffect(() => {
    targetLength.current = length
  }, [length])

  useEffect(() => {
    if (!animate || !id || failed) return
    let frame = 0
    let last: number | undefined
    let budget = 0
    function reveal(now: number) {
      const length = targetLength.current
      if (cursor.current.id === id && cursor.current.end > length) {
        cursor.current = { id, end: 0, batches: emptyBatches }
        setDisplay(cursor.current)
      }
      const previous = cursor.current.id === id ? cursor.current : { id, end: 0, batches: emptyBatches }
      const backlog = Math.max(0, length - previous.end)
      budget += (last === undefined ? 0 : Math.min(now - last, 50)) * (backlog > 40 ? 0.14 : 0.06)
      if (backlog === 0) budget = 0
      last = now
      const count = Math.min(backlog, Math.floor(budget))
      const fresh = previous.batches.filter((batch) => now - batch.at < 120)
      if (count > 0) {
        budget -= count
        const end = previous.end + count
        cursor.current = { id, end, batches: [...fresh, { start: previous.end, end, at: now }] }
        setDisplay(cursor.current)
      } else if (fresh.length !== previous.batches.length) {
        cursor.current = { ...previous, batches: fresh }
        setDisplay(cursor.current)
      }
      if (running || backlog > count || (cursor.current.id === id && cursor.current.batches.length > 0)) {
        frame = requestAnimationFrame(reveal)
      }
    }
    frame = requestAnimationFrame(reveal)
    return () => cancelAnimationFrame(frame)
  }, [animate, id, running, failed])

  // An interrupted reply stops the reveal, so show everything that arrived.
  const end = animate && !failed ? (display.id === id ? display.end : 0) : length
  return {
    text: letters.slice(0, end).join(''),
    pending: !failed && end < length,
    batches: animate && display.id === id && !failed ? display.batches : emptyBatches,
    letters,
  }
}

