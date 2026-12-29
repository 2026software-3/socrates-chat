import { Link, useLocation } from 'react-router'
import { cn } from 'cn'
import { LANG_LABELS } from '@/i18n/define'
import { useI18n } from '@/i18n'
import { SCHOOL } from '../entry/plan'

export type ColophonProps = {
  showReportLink?: boolean
  /** 重播首次使用指引；沒有指引的角色不給，「使用說明」就不顯示。 */
  onOpenGuide?: () => void
  className?: string
}

const COLOPHON_ACTION_CLASS =
  'type-note inline-flex min-h-11 cursor-pointer items-center border-0 bg-transparent p-0 text-ink no-underline hover:text-chalk hover:underline hover:decoration-chalk hover:underline-offset-4 focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-chalk'

export function Colophon({ showReportLink = false, onOpenGuide, className }: ColophonProps) {
  const { lang, t } = useI18n()
  const { pathname, search, hash } = useLocation()

  return (
    <footer
      data-guide-shell=""
      className={cn(
        'vedute-colophon mt-auto flex flex-col gap-3.5 bg-paper px-4 pt-5 pb-7 lg:px-10',
        className,
      )}
    >
      <div aria-hidden="true" className="h-1 w-full border-t border-b border-ink" />
      <div className="flex flex-col items-start gap-2.5 lg:flex-row lg:items-baseline lg:justify-between">
        <p className="flex flex-wrap items-baseline gap-x-3 gap-y-1 text-ink-soft">
          <span aria-hidden="true" className="vedute-colophon-greek">{SCHOOL} · 2026</span>
          <span className="type-note">{t('shell.brand')}</span>
        </p>

        <nav aria-label={t('shell.colophon.nav')} className="flex flex-wrap items-center gap-x-5 gap-y-1">
          {onOpenGuide && (
            <button type="button" onClick={onOpenGuide} className={COLOPHON_ACTION_CLASS}>
              {t('shell.colophon.guide')}
            </button>
          )}
          <Link to="/privacy" state={{ from: `${pathname}${search}${hash}` }} className={COLOPHON_ACTION_CLASS}>
            {t('shell.colophon.privacy')}
          </Link>
          {showReportLink && (
            <Link to="/complaint" className={COLOPHON_ACTION_CLASS}>
              {t('complaints.nav')}
            </Link>
          )}
          <span className="type-note inline-flex min-h-11 items-center text-ink">
            {t('shell.colophon.language', { lang: LANG_LABELS[lang] })}
          </span>
        </nav>
      </div>
    </footer>
  )
}
