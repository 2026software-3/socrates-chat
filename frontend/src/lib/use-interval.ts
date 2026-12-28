import { useEffect, useEffectEvent } from 'react'
import { whileVisible } from './while-visible'

export function useInterval(callback: () => void, delay: number | null) {
  const tick = useEffectEvent(callback)

  useEffect(() => {
    if (delay === null) return
    return whileVisible((resumed) => {
      if (resumed) tick()
      const timer = setInterval(() => tick(), delay)
      return () => clearInterval(timer)
    })
  }, [delay])
}
