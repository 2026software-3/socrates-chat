import { useCallback, type ReactNode } from 'react'
import { useT } from '@/i18n'

/** 邏輯樹的原句所在的回合，以及屬於它的訊息。 */
export type MarkedRound = { number: number; ids: string[] }

/** 屬於標出的回合時，加上底色；第一則上方寫出是第幾回合。 */
export function InRound({ round, id, children }: { round: MarkedRound | undefined; id: string; children: ReactNode }) {
  if (!round?.ids.includes(id)) return children
  return (
    <div data-round="" className="dialogue-round">
      {round.ids[0] === id ? <RoundMark count={round.number} /> : null}
      {children}
    </div>
  )
}

function RoundMark({ count }: { count: number }) {
  const t = useT()
  // 進頁時停在這一回合：先捲對話串，頁面本身只在看不到時才捲
  const arrive = useCallback((element: HTMLElement | null) => {
    const log = element?.closest('[role="log"]')
    if (!element || !log) return
    log.scrollTop += element.getBoundingClientRect().top - log.getBoundingClientRect().top - 12
    element.focus({ preventScroll: true })
    element.scrollIntoView?.({ block: 'nearest' })
  }, [])
  return <p ref={arrive} tabIndex={-1} className="type-note mb-2 w-fit scroll-mt-20 font-bold text-ink">{t('chat.thread.roundMark', { count })}</p>
}
