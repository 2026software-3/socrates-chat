import { useRef } from 'react'
import { Link } from 'react-router'
import { cn } from 'cn'
import { useT } from '@/i18n'
import { FREQUENT_AREA_IDS, type ShellArea, type ShellRole } from './areas'
import { useNavMark } from './nav-mark'

export type TabBarProps = {
  role: ShellRole
  areas: ShellArea[]
  currentArea?: ShellArea
  sheetOpen: boolean
  onOpenSheet: (trigger: HTMLElement | null) => void
}

function PlazaMiniIcon() {
  return (
    <svg viewBox="0 0 30 21" aria-hidden="true" focusable="false" data-passage="door" className="block h-[21px] w-[30px]">
      <rect x="0.5" y="0.5" width="29" height="20" fill="none" stroke="currentColor" />
      <path d="M6 3h4v2H8v3h2v2H6z" fill="currentColor" />
      <circle cx="7.6" cy="14" r="2" fill="currentColor" />
      <rect x="12" y="15.5" width="11" height="2.5" fill="currentColor" />
      <path d="M13 1C15 5 19 9 27 17" fill="none" stroke="currentColor" strokeWidth="0.8" strokeDasharray="1.6 1.2" />
    </svg>
  )
}

export function TabBar({ role, areas, currentArea, sheetOpen, onOpenSheet }: TabBarProps) {
  const t = useT()
  const plazaBtnRef = useRef<HTMLButtonElement>(null)
  const menu = useRef<HTMLElement>(null)
  useNavMark(menu)
  const frequentIds = FREQUENT_AREA_IDS[role]
  const frequentAreas = areas.filter((a) => frequentIds.includes(a.id))
  const isElsewhere = currentArea !== undefined && !frequentIds.includes(currentArea.id)

  const plazaLabel = isElsewhere ? t(currentArea.shortLabelKey ?? currentArea.labelKey) : t('shell.plan.plaza')

  return (
    <nav
      ref={menu}
      data-guide-shell="bottom"
      aria-label={t('shell.nav.tabBar')}
      className="vedute-double-rule-t vedute-tabbar fixed inset-x-0 bottom-0 z-25 grid grid-cols-4 bg-paper md:hidden"
    >
      {frequentAreas.map((area) => {
        const isCurrent = currentArea?.id === area.id
        return (
          <Link
            key={area.id}
            to={area.to}
            aria-current={isCurrent ? 'page' : undefined}
            className={cn(
              'vedute-nav-text relative flex min-h-[60px] flex-col items-center justify-center gap-px px-0.5 pt-2 pb-1.5 no-underline focus-visible:outline-2 focus-visible:-outline-offset-4 focus-visible:outline-chalk',
              isCurrent ? 'text-chalk-deep' : 'text-ink-soft',
            )}
          >
            {isCurrent && (
              <span aria-hidden="true" data-nav-mark="" className="absolute top-0 left-1/2 h-0.5 w-11.5 -translate-x-1/2 bg-chalk" />
            )}
            <span aria-hidden="true" className="type-greek-label">
              {area.numeral}
            </span>
            <span className={cn('type-note max-w-full truncate', isCurrent && 'font-bold')}>
              {t(area.labelKey)}
            </span>
          </Link>
        )
      })}

      <button
        ref={plazaBtnRef}
        type="button"
        aria-haspopup="dialog"
        aria-expanded={sheetOpen}
        aria-controls="vedute-plan-sheet"
        aria-current={isElsewhere ? 'page' : undefined}
        onClick={() => onOpenSheet(plazaBtnRef.current)}
        className={cn(
          'vedute-nav-text relative flex min-h-[60px] cursor-pointer flex-col items-center justify-center gap-px border-0 bg-transparent px-0.5 pt-2 pb-1.5 focus-visible:outline-2 focus-visible:-outline-offset-4 focus-visible:outline-chalk',
          isElsewhere ? 'text-chalk-deep' : 'text-ink-soft',
        )}
      >
        {isElsewhere && (
          <span aria-hidden="true" data-nav-mark="" className="absolute top-0 left-1/2 h-0.5 w-11.5 -translate-x-1/2 bg-chalk" />
        )}
        <PlazaMiniIcon />
        <span className={cn('type-note max-w-full truncate', isElsewhere && 'font-bold')}>
          {isElsewhere && <span aria-hidden="true">{currentArea.numeral}・</span>}
          {plazaLabel}
        </span>
      </button>
    </nav>
  )
}
