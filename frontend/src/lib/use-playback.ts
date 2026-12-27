import { useEffect, useEffectEvent } from 'react'

/** Ends a playing effect after its duration, on the next press or key, or when the page is hidden. */
export function usePlayback(playing: boolean, onEnd: () => void, durationMs?: number) {
  const end = useEffectEvent(onEnd)
  useEffect(() => {
    if (!playing) return
    const onPress = () => end()
    const onKey = (event: KeyboardEvent) => { if (!event.repeat) end() }
    const onHide = () => { if (document.hidden) end() }
    document.addEventListener('pointerdown', onPress, true)
    document.addEventListener('keydown', onKey, true)
    document.addEventListener('visibilitychange', onHide)
    const timer = durationMs === undefined ? undefined : window.setTimeout(() => end(), durationMs)
    return () => {
      document.removeEventListener('pointerdown', onPress, true)
      document.removeEventListener('keydown', onKey, true)
      document.removeEventListener('visibilitychange', onHide)
      window.clearTimeout(timer)
    }
  }, [playing, durationMs])
}
