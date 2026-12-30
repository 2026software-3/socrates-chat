import { useRef, useState, type ReactNode, type RefObject } from 'react'
import { Link, useNavigate } from 'react-router'
import { X } from 'lucide-react'
import { cn } from 'cn'
import { Button } from '@/components/vedute/button'
import { useT } from '@/i18n'
import { buildingNameKey, type BuildingId, type ShellArea } from './areas'
import { useFocusTrap } from './focus-trap'
import { AgoraPlan } from './agora-plan'
import { useNavMark } from './nav-mark'
import { useAnimatedPresence } from './presence'

export type LegendListProps = {
  areas: ShellArea[]
  currentAreaId?: string
  hoveredBuilding?: BuildingId | null
  onHoverBuilding?: (building: BuildingId | null) => void
  onNavigate?: () => void
  columns?: 1 | 2
  navLabel?: string
  className?: string
}

export function LegendList({
  areas,
  currentAreaId,
  hoveredBuilding,
  onHoverBuilding,
  onNavigate,
  columns = 1,
  navLabel,
  className,
}: LegendListProps) {
  const t = useT()
  const menu = useRef<HTMLOListElement>(null)
  useNavMark(menu)

  const list = (
    <ol
      ref={menu}
      className={cn(
        'isolate m-0 list-none border-t border-ink p-0',
        columns === 2 ? 'grid grid-cols-2 gap-x-3' : 'flex flex-col',
        className,
      )}
      style={{ borderTopWidth: 'var(--stroke-emphasis)' }}
    >
      {areas.map((area) => {
        const isCurrent = area.id === currentAreaId
        const isHovered = hoveredBuilding === area.building
        return (
          <li key={area.id}>
            <Link
              to={area.to}
              aria-current={isCurrent ? 'page' : undefined}
              onClick={onNavigate}
              onPointerEnter={onHoverBuilding ? () => onHoverBuilding(area.building) : undefined}
              onPointerLeave={onHoverBuilding ? () => onHoverBuilding(null) : undefined}
              className={cn(
                'relative grid min-h-12 grid-cols-[30px_minmax(0,1fr)] items-center gap-x-2 border-b border-ink-faint py-1.5 pr-2 pl-1.5 no-underline outline-none focus-visible:outline-2 focus-visible:-outline-offset-2 focus-visible:outline-chalk',
                columns === 2 && 'min-h-13',
              )}
            >
              {isCurrent && (
                // Behind the text of every item, so nothing is covered while it slides past
                <span aria-hidden="true" data-nav-mark="" className="absolute inset-x-0 top-0 -bottom-px -z-1 bg-surface">
                  <span className="absolute top-2 bottom-[13px] left-0 w-0.5 bg-chalk" />
                </span>
              )}
              <span
                aria-hidden="true"
                className={cn(
                  'vedute-nav-text type-greek-label text-center',
                  isCurrent ? 'text-chalk' : 'text-ink-soft',
                )}
              >
                {area.numeral}
              </span>
              <span className="flex min-w-0 flex-col">
                <span
                  className={cn(
                    'vedute-nav-text truncate',
                    isCurrent ? 'type-body-strong text-chalk' : 'type-body text-ink',
                    !isCurrent && isHovered && 'text-chalk',
                  )}
                >
                  {t(area.labelKey)}
                </span>
                <span aria-hidden="true" className="type-legend truncate text-ink-soft">
                  {t(buildingNameKey(area.building))}
                </span>
              </span>
            </Link>
          </li>
        )
      })}
    </ol>
  )

  if (!navLabel) return list
  return <nav aria-label={navLabel}>{list}</nav>
}

export type SidebarProps = {
  areas: ShellArea[]
  currentArea?: ShellArea
  onNavigate?: () => void
  footerExtra?: ReactNode
  className?: string
}

export function Sidebar({ areas, currentArea, onNavigate, footerExtra, className }: SidebarProps) {
  const t = useT()
  const navigate = useNavigate()
  const [hovered, setHovered] = useState<BuildingId | null>(null)

  function handleSelectArea(area: ShellArea) {
    navigate(area.to)
    onNavigate?.()
  }

  return (
    <div
      data-vedute-sidebar=""
      className={cn(
        'vedute-sidebar-fixed flex h-full flex-col gap-4 border-r border-ink-faint bg-paper px-4 pt-[26px] pb-6',
        className,
      )}
    >
      <div className="flex flex-col gap-1.5">
        <AgoraPlan
          areas={areas}
          currentAreaId={currentArea?.id}
          hoveredBuilding={hovered}
          onHoverBuilding={setHovered}
          onSelectArea={handleSelectArea}
        />
        <div className="flex items-baseline justify-between gap-2 text-ink-soft">
          <span aria-hidden="true" className="type-greek-small">
            ΑΓΟΡΑ
          </span>
          <span className="type-note">
            {currentArea ? (
              <>
                <span aria-hidden="true">{t('shell.plan.youAreAt', { numeral: currentArea.numeral })}</span>
                <span className="sr-only">{t('shell.plan.here', { label: t(currentArea.labelKey) })}</span>
              </>
            ) : '—'}
          </span>
        </div>
      </div>

      <LegendList
        areas={areas}
        currentAreaId={currentArea?.id}
        hoveredBuilding={hovered}
        onHoverBuilding={setHovered}
        onNavigate={onNavigate}
        navLabel={t('shell.nav.main')}
      />

      <div className="flex-1" />

      {footerExtra}
    </div>
  )
}

export type SidebarDrawerProps = {
  open: boolean
  onClose: () => void
  returnFocusTo?: RefObject<HTMLElement | null>
  areas: ShellArea[]
  currentArea?: ShellArea
  footerExtra?: ReactNode
}

const DRAWER_TRANSITION_MS = 260

export function SidebarDrawer({
  open,
  onClose,
  returnFocusTo,
  areas,
  currentArea,
  footerExtra,
}: SidebarDrawerProps) {
  const t = useT()
  const drawerRef = useRef<HTMLDivElement>(null)
  const { mounted, shown } = useAnimatedPresence(open, DRAWER_TRANSITION_MS)
  useFocusTrap(drawerRef, open, onClose, returnFocusTo)

  if (!mounted) return null

  return (
    <>
      <div
        aria-hidden="true"
        onClick={open ? onClose : undefined}
        className={cn(
          'vedute-scrim fixed inset-0 z-30 hidden md:block lg:hidden',
          shown && 'is-open',
        )}
      />
      <div
        ref={drawerRef}
        id="vedute-sidebar-drawer"
        role={open ? 'dialog' : undefined}
        aria-modal={open || undefined}
        aria-hidden={!open || undefined}
        aria-label={open ? t('shell.nav.main') : undefined}
        inert={!open}
        tabIndex={-1}
        className={cn(
          'vedute-drawer fixed inset-y-0 left-0 z-35 hidden flex-col overflow-y-auto border-r border-ink-faint bg-paper outline-none md:flex lg:hidden',
          shown && 'is-open',
          !open && 'pointer-events-none',
        )}
      >
        <div className="flex items-center justify-end px-2 pt-1">
          <Button variant="icon" aria-label={t('shell.nav.close')} onClick={onClose}>
            <X aria-hidden="true" />
          </Button>
        </div>
        <Sidebar
          areas={areas}
          currentArea={currentArea}
          onNavigate={onClose}
          footerExtra={footerExtra}
          className="h-auto flex-1 border-r-0 pt-0"
        />
      </div>
    </>
  )
}
