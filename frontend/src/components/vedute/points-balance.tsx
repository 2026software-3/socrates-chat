import { useEffect, useState } from 'react'
import { useMediaQuery } from '@/hooks/use-media-query'
import { usePlayback } from '@/lib/use-playback'
import './points-balance.css'

// The count starts when the first coins of a claimed task arrive (task-effects.css).
const DELAY_MS = 600
const DURATION_MS = 700

/** The student's balance. A higher value counts up on top of the text, which always holds the final value. */
export function PointsBalance({ value, format }: { value: number; format: (points: number) => string }) {
  const still = useMediaQuery('(prefers-reduced-motion: reduce)')
  const [target, setTarget] = useState(value)
  const [roll, setRoll] = useState<{ from: number; to: number }>()
  const [shown, setShown] = useState(value)
  if (value !== target) {
    setTarget(value)
    setShown(roll ? shown : target)
    setRoll(!still && value > target ? { from: roll ? shown : target, to: value } : undefined)
  }

  useEffect(() => {
    if (!roll) return
    const started = performance.now()
    let frame = requestAnimationFrame(function step(now) {
      const progress = Math.max(0, (now - started - DELAY_MS) / DURATION_MS)
      if (progress >= 1) {
        setRoll(undefined)
        return
      }
      setShown(Math.round(roll.from + (roll.to - roll.from) * progress))
      frame = requestAnimationFrame(step)
    })
    return () => cancelAnimationFrame(frame)
  }, [roll])
  usePlayback(roll !== undefined, () => setRoll(undefined))

  return (
    <span className="vedute-points-balance" data-rolling={roll ? '' : undefined}>
      <span>{format(value)}</span>
      {roll && <span className="vedute-points-rolling" aria-hidden="true">{format(shown)}</span>}
    </span>
  )
}
