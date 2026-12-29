import type { ReactNode } from 'react'
import { Link } from 'react-router'
import { cn } from 'cn'
import { useT } from '@/i18n'
import { InfoHint, type InfoHintProps } from '../info-hint'
import { sites } from '../entry/plan'
import { HEADER_WASH, type AreaSubTab, type HeaderWash, type ShellArea } from './areas'
import { CarvedInscription } from './carved-inscription'
import { PLATES } from './plates'

export type HeaderCrumb = { label: string; to?: string }

const WASH_CLASS: Record<Exclude<HeaderWash, 'none'>, string> = {
  aerugo: 'bg-aerugo',
  ochra: 'bg-ochra-graphic',
  caeruleum: 'bg-caeruleum',
}

export type PageHeaderProps = {
  title: ReactNode
  subtitle?: ReactNode
  /** 背景說明（怎麼計算、為什麼有這個狀態）：收在標題旁的說明圖示。操作前一定要知道的事不要放這裡。 */
  hint?: string
  /** 說明圖示的種類；AI 產生的內容用 ai。 */
  hintKind?: InfoHintProps['kind']
  crumbs?: HeaderCrumb[]
  actions?: ReactNode
  area?: ShellArea
  asHeading?: boolean
  className?: string
}

export function PageHeader({
  title,
  subtitle,
  hint,
  hintKind,
  crumbs,
  actions,
  area,
  asHeading = true,
  className,
}: PageHeaderProps) {
  const t = useT()
  const building = area?.building ?? 'south'
  const plate = PLATES[building]
  const wash = HEADER_WASH[building]
  const TitleTag = asHeading ? 'h1' : 'p'

  return (
    <div
      data-vedute-page-header=""
      className={cn(
        'relative min-h-[150px] w-full overflow-hidden border-b border-ink bg-paper md:min-h-[176px]',
        className,
      )}
    >
      <picture className="pointer-events-none absolute inset-0 block size-full">
        <source media="(max-width: 767px)" type="image/avif" srcSet={plate.smAvif} />
        <source media="(max-width: 767px)" type="image/webp" srcSet={plate.smWebp} />
        <source type="image/avif" srcSet={plate.lgAvif} />
        <img src={plate.lgWebp} alt="" aria-hidden="true" className="size-full object-cover" />
      </picture>

      {wash !== 'none' && (
        <div
          aria-hidden="true"
          data-vedute-wash={wash}
          className={cn('pointer-events-none absolute inset-0 opacity-35 mix-blend-multiply', WASH_CLASS[wash])}
        />
      )}

      <div aria-hidden="true" className="vedute-page-header-fade pointer-events-none absolute inset-0" />

      {area && (
        <span
          aria-hidden="true"
          data-vedute-header-pin=""
          className="vedute-pin-lg absolute top-3 right-4 z-10 inline-grid place-items-center select-none"
        >
          {area.numeral}
        </span>
      )}

      <div className="relative z-10 flex min-h-[150px] flex-col justify-end gap-1 px-4 pt-7 pb-5 md:min-h-[176px] md:px-7 lg:px-10">
        {crumbs && crumbs.length > 0 && (
          <nav aria-label="breadcrumb" className="type-note flex flex-wrap items-center gap-x-1.5 text-ink-soft">
            {crumbs.map((crumb, idx) => (
              <span key={`${idx}-${crumb.label}`} className="inline-flex min-w-0 items-center gap-x-1.5 wrap-anywhere">
                {idx > 0 && <span aria-hidden="true">/</span>}
                {crumb.to ? (
                  <Link
                    to={crumb.to}
                    className="text-ink-soft no-underline hover:text-chalk hover:underline hover:underline-offset-4 focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-chalk"
                  >
                    {crumb.label}
                  </Link>
                ) : (
                  <span aria-current="page" className="text-ink">
                    {crumb.label}
                  </span>
                )}
              </span>
            ))}
          </nav>
        )}

        <div className="flex flex-wrap items-end justify-between gap-4">
          <div className="flex min-w-0 flex-col gap-1">
            <div className="flex items-center gap-2">
              <TitleTag className="type-h1 min-w-0 wrap-anywhere text-ink">{title}</TitleTag>
              {hint && <InfoHint kind={hintKind} label={typeof title === 'string' ? t('common.hint.about', { topic: title }) : t('common.hint.info')}>{hint}</InfoHint>}
            </div>
            <CarvedInscription
              text={sites[building].la}
              delayMs={380}
              animateKey={area ? `${area.id}-${area.building}` : building}
              variant="header"
            />
            {subtitle && <div className="type-body hidden text-ink-soft md:block">{subtitle}</div>}
          </div>
          {actions && <div className="flex shrink-0 flex-wrap items-center gap-2">{actions}</div>}
        </div>
      </div>
    </div>
  )
}

export type PageTitleProps = {
  title: ReactNode
  eyebrow?: ReactNode
  inscription?: string
  note?: ReactNode
  actions?: ReactNode
  className?: string
}

export function PageTitle({ title, eyebrow, inscription, note, actions, className }: PageTitleProps) {
  return (
    <div className={cn('flex flex-wrap items-center justify-between gap-4', className)}>
      <div className="flex min-w-0 flex-col gap-1">
        {eyebrow && <p className="type-note tracking-[0.12em] text-ink-soft">{eyebrow}</p>}
        <div className="flex flex-wrap items-baseline gap-x-4 gap-y-1">
          <h1 className="type-h1 min-w-0 wrap-anywhere text-ink">{title}</h1>
          {inscription && (
            <span aria-hidden="true" className="vedute-inscription vedute-inscription-header">
              {inscription}
            </span>
          )}
          {note && <p className="type-note text-chalk-deep">{note}</p>}
        </div>
      </div>
      {actions && <div className="flex shrink-0 flex-wrap items-center gap-2">{actions}</div>}
    </div>
  )
}

export type AreaSubTabsProps = {
  tabs: AreaSubTab[]
  pathname: string
  className?: string
}

export function AreaSubTabs({ tabs, pathname, className }: AreaSubTabsProps) {
  const t = useT()
  const activeTabTo = tabs
    .filter((tab) => pathname === tab.to || pathname.startsWith(`${tab.to}/`))
    .sort((a, b) => b.to.length - a.to.length)[0]?.to
  return (
    <nav
      aria-label={t('shell.nav.subPages')}
      className={cn(
        'flex gap-7 overflow-x-auto overflow-y-hidden border-b border-ink-faint px-4 md:px-7 lg:px-10',
        className,
      )}
    >
      {tabs.map((tab) => {
        const isCurrent = tab.to === activeTabTo
        return (
          <Link
            key={tab.to}
            to={tab.to}
            aria-current={isCurrent ? 'page' : undefined}
            className={cn(
              'vedute-area-tab inline-flex min-h-11 shrink-0 items-center whitespace-nowrap no-underline focus-visible:outline-2 focus-visible:-outline-offset-2 focus-visible:outline-chalk',
              isCurrent ? 'type-body-strong text-ink' : 'type-body text-ink-soft hover:text-chalk',
            )}
          >
            {t(tab.labelKey)}
          </Link>
        )
      })}
    </nav>
  )
}
