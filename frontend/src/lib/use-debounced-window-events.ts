import { useEffect, useEffectEvent } from 'react'

export function useDebouncedWindowEvents(events: readonly string[], callback: () => void, delay: number) {
  const notify = useEffectEvent(callback)

  useEffect(() => {
    let timer: ReturnType<typeof setTimeout> | undefined
    const schedule = () => {
      clearTimeout(timer)
      timer = setTimeout(() => notify(), delay)
    }

    for (const event of events) window.addEventListener(event, schedule)
    return () => {
      for (const event of events) window.removeEventListener(event, schedule)
      clearTimeout(timer)
    }
  }, [delay, events])
}
