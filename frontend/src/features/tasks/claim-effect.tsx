import type { CSSProperties } from 'react'
import { createPortal } from 'react-dom'
import { usePlayback } from '@/lib/use-playback'
import type { ClaimFlight } from './claim-flight'
import './task-effects.css'

const COINS = 7
const DURATION_MS = 1500
const CELEBRATION_MS = 2000

const vars = (values: Record<`--${string}`, string | number>) => values as CSSProperties

export function ClaimEffect({ flight, celebrate, onDone }: { flight: ClaimFlight; celebrate: boolean; onDone: () => void }) {
  const { coinsFrom, coinsTo } = flight
  usePlayback(true, onDone, celebrate ? CELEBRATION_MS : DURATION_MS)

  return createPortal(
    <div className="vedute-claim-effect" aria-hidden="true">
      {Array.from({ length: COINS }, (_, i) => (
        <span key={i} className="vedute-claim-coin" style={{
          left: coinsFrom.x,
          top: coinsFrom.y,
          ...vars({
            '--dx': `${coinsTo.x - coinsFrom.x}px`,
            '--dy': `${coinsTo.y - coinsFrom.y}px`,
            '--spread': `${(i - (COINS - 1) / 2) * 14}px`,
            '--delay': `${i * 60}ms`,
          }),
        }}>
          <svg viewBox="0 0 24 24">
            <circle cx="12" cy="12" r="10.5" />
            <path d="M7.5 10.5h9L12 7zM9 11v5M12 11v5M15 11v5M7.5 16.5h9" />
          </svg>
        </span>
      ))}
    </div>,
    document.body,
  )
}
