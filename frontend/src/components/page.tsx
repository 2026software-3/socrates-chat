import { createContext, useContext, type ReactNode } from 'react'
import { createPortal } from 'react-dom'
import { Link } from 'react-router'
import { Alert, AlertDescription, AlertTitle } from '@/components/ui/alert'
import { Button } from '@/components/ui/button'
import { Skeleton } from '@/components/ui/skeleton'
import { InfoHint, type InfoHintProps } from '@/components/vedute/info-hint'
import { PageHeader as VedutePageHeader, useShellHeaderBridge } from '@/components/vedute/shell'
import { errorText, useT } from '@/i18n'
import { isApiError } from '@/lib/api'

export const WorkspaceContext = createContext<string | null>(null)

export type Crumb = { label: string; to?: string }

export function PageHeader({
  title,
  description,
  hint,
  hintKind,
  actions,
  crumbs,
}: {
  title: string
  description?: ReactNode
  /** 背景說明，收在標題旁的說明圖示。 */
  hint?: string
  /** 說明圖示的種類；AI 產生的內容用 ai。 */
  hintKind?: InfoHintProps['kind']
  actions?: ReactNode
  crumbs?: Crumb[]
}) {
  const t = useT()
  const workspace = useContext(WorkspaceContext)
  const shell = useShellHeaderBridge(title)

  if (shell?.mode === 'work') {
    if (!shell.headerSlot) return null
    return (
      <>
        {createPortal(
          <VedutePageHeader
            title={title}
            subtitle={description}
            hint={hint}
            hintKind={hintKind}
            crumbs={crumbs}
            area={shell.area}
          />,
          shell.headerSlot,
        )}
        {actions ? <div className="flex flex-wrap items-center justify-end gap-2">{actions}</div> : null}
      </>
    )
  }

  return (
    <div className="flex flex-wrap items-end justify-between gap-4">
      <div className="flex min-w-0 flex-col gap-1">
        {crumbs && crumbs.length > 0 ? (
          <nav aria-label="breadcrumb" className="text-muted-foreground mb-3 flex flex-wrap items-center gap-x-1.5 text-xs">
            {workspace ? <span>{workspace}</span> : null}
            {crumbs.map((c, i) => (
              <span key={`${i}-${c.label}`} className="flex items-center gap-x-1.5">
                {workspace || i > 0 ? <span aria-hidden>／</span> : null}
                {c.to ? (
                  <Link to={c.to} className="hover:text-foreground underline-offset-4 hover:underline">
                    {c.label}
                  </Link>
                ) : (
                  <span aria-current="page">{c.label}</span>
                )}
              </span>
            ))}
          </nav>
        ) : workspace ? (
          <p className="text-muted-foreground text-xs">{`${workspace}／${title}`}</p>
        ) : null}
        <div className="flex items-center gap-2">
          <h1 className={workspace ? 'text-3xl leading-9 font-bold' : 'text-2xl leading-8 font-medium'}>{title}</h1>
          {hint ? <InfoHint kind={hintKind} label={t('common.hint.about', { topic: title })}>{hint}</InfoHint> : null}
        </div>
        {description ? <p className="text-muted-foreground text-xs">{description}</p> : null}
      </div>
      {actions}
    </div>
  )
}

export function Page({
  title,
  description,
  hint,
  hintKind,
  actions,
  crumbs,
  children,
}: {
  title: string
  description?: ReactNode
  /** 背景說明，收在標題旁的說明圖示。 */
  hint?: string
  /** 說明圖示的種類；AI 產生的內容用 ai。 */
  hintKind?: InfoHintProps['kind']
  actions?: ReactNode
  crumbs?: Crumb[]
  children: ReactNode
}) {
  return (
    <section className="space-y-6">
      <PageHeader title={title} description={description} hint={hint} hintKind={hintKind} actions={actions} crumbs={crumbs} />
      {children}
    </section>
  )
}

export function LoadingBlock() {
  const t = useT()
  return (
    <div role="status" aria-live="polite" className="space-y-2">
      <span className="sr-only">{t('common.loading')}</span>
      <Skeleton className="h-6 w-1/3" />
      <Skeleton className="h-24 w-full" />
    </div>
  )
}

export function ErrorBlock({ error, onRetry }: { error: unknown; onRetry?: () => void }) {
  const t = useT()
  return (
    <Alert variant="destructive" role="alert">
      <AlertTitle>{errorText(t, error)}</AlertTitle>
      {isApiError(error) && error.requestId ? (
        <AlertDescription>{t('common.requestId', { id: error.requestId })}</AlertDescription>
      ) : null}
      {onRetry ? (
        <Button type="button" variant="outline" size="sm" className="mt-2" onClick={onRetry}>
          {t('common.retry')}
        </Button>
      ) : null}
    </Alert>
  )
}

export function EmptyBlock({ children }: { children?: ReactNode }) {
  const t = useT()
  return <p className="text-muted-foreground rounded-md border border-dashed p-6 text-center text-sm">{children ?? t('common.empty')}</p>
}
