import { useContext, useId, useRef, useState } from 'react'
import { Coins } from 'lucide-react'
import preview from '@/assets/socrates-preview.png'
import { PageHeader } from '@/components/page'
import { Alert } from '@/components/vedute/alert'
import { Button } from '@/components/vedute/button'
import { StudentPointsContext } from '@/components/vedute/shell/shell-context'
import { Skeleton, SkeletonRegion } from '@/components/vedute/skeleton'
import { StatusChip } from '@/components/vedute/status-chip'
import { Toast, type ToastNotification } from '@/components/vedute/toast'
import { errorText, useI18n } from '@/i18n'
import { api, isApiError } from '@/lib/api'
import { useFetch } from '@/lib/use-fetch'

import { partName, type PartView } from './part'

const grid = 'grid grid-cols-2 gap-3 md:grid-cols-1 lg:grid-cols-3'
const card = 'flex min-w-0 flex-col items-center gap-2 rounded-xs border border-ink-faint bg-paper p-3 text-center'

function PartCard({ part, name, price, disabled, buying, onBuy }: {
  part: PartView
  name: string
  price: string
  disabled: boolean
  buying: boolean
  onBuy: () => void
}) {
  const { t } = useI18n()
  const titleId = useId()

  return (
    <section aria-labelledby={titleId} className={card}>
      <h3 id={titleId} className="type-body-strong wrap-anywhere">{name}</h3>
      <p className="type-note text-ink-soft tabular-nums">{price}</p>
      <div className="flex flex-wrap justify-center gap-1">
        {part.owned && <StatusChip tone="active">{t('parts.owned')}</StatusChip>}
        {!part.enabled && <StatusChip tone="inactive">{t('parts.disabled')}</StatusChip>}
        {part.enabled && !part.owned && <StatusChip tone="draft">{t('parts.available')}</StatusChip>}
      </div>
      {part.enabled && !part.owned && (
        <Button className="mt-auto w-full" disabled={disabled} onClick={onBuy}>
          {t(buying ? 'parts.buying' : 'parts.buy')}<Coins aria-hidden="true" />
        </Button>
      )}
    </section>
  )
}

export function PartsPage() {
  const { t, lang } = useI18n()
  const { data, loading, error, reload } = useFetch<PartView[]>('/api/parts')
  const balance = useContext(StudentPointsContext)
  const [busy, setBusy] = useState<string>()
  const [purchaseError, setPurchaseError] = useState<{ id: number; error: unknown; part: PartView }>()
  const [purchased, setPurchased] = useState<{ id: number; part: PartView }>()
  const results = useRef(0)
  const inFlight = useRef(false)
  const numbers = new Intl.NumberFormat(lang)
  const purchaseDisabled = busy !== undefined || loading || !!error || !balance?.data || balance.loading || !!balance.error

  async function buy(part: PartView) {
    if (inFlight.current || purchaseDisabled || !part.enabled || part.owned) return
    inFlight.current = true
    setBusy(part.id)
    setPurchaseError(undefined)
    setPurchased(undefined)
    try {
      const bought = await api.post<PartView>(`/api/parts/${encodeURIComponent(part.id)}/purchase`)
      setPurchased({ id: ++results.current, part: bought })
    } catch (error) {
      setPurchaseError({ id: ++results.current, error, part })
    } finally {
      reload()
      balance?.reload()
      inFlight.current = false
      setBusy(undefined)
    }
  }

  const failure = purchaseError?.error
  const code = isApiError(failure) ? failure.code : undefined
  const currentPart = purchaseError && !loading && !error
    ? data?.find((part) => part.id === purchaseError.part.id)
    : undefined
  const changedPrice = currentPart && currentPart.price !== purchaseError?.part.price
  let purchaseMessage = errorText(t, failure)
  if (code === 'not_found') {
    purchaseMessage = t('parts.unavailable')
  } else if (code === 'insufficient_points' && currentPart && changedPrice) {
    purchaseMessage = t('parts.changedPrice', { points: numbers.format(currentPart.price) })
  }
  // 點數不足、已擁有、已停用這類預期中的結果學生看得懂，不需要回報，所以不顯示錯誤代碼；
  // 伺服器或網路問題才附上代碼，方便回報時查詢。
  const expected = isApiError(failure) && failure.status < 500
  if (isApiError(failure) && failure.requestId && !expected) {
    purchaseMessage = `${purchaseMessage} ${t('common.requestId', { id: failure.requestId })}`
  }
  // 兌換結果是操作造成、一次性的結果，照 DESIGN.md「怎麼選」用 Toast。
  // 失敗後要等商品重新載入完，才知道是不是改價，避免 Toast 中途換字、被念兩次。
  const notification: ToastNotification | null = purchaseError && !loading
    ? { id: purchaseError.id, kind: 'error', message: purchaseMessage }
    : purchased
      ? { id: purchased.id, kind: 'success', message: t('parts.success', { part: partName(purchased.part, lang), points: numbers.format(purchased.part.price) }) }
      : null

  return (
    <>
      <PageHeader title={t('shell.area.student.companion')} />
      <div className="border border-ink-faint bg-paper md:grid md:grid-cols-2 lg:grid-cols-5">
        <div className="grid place-items-center p-4 md:order-last lg:col-span-2">
          <img src={preview} alt={t('companion.base')} width={351} height={659}
            className="h-60 w-auto md:h-100 lg:h-136" />
        </div>
        <div className="min-w-0 space-y-4 border-t border-ink-faint bg-paper-deep p-3 md:border-t-0 md:border-r md:p-4 lg:col-span-3 lg:p-6">
          <div className="flex flex-wrap items-baseline justify-between gap-2">
            <h2 className="type-h2">{t('companion.store')}</h2>
            {balance?.loading && !balance.data && (
              <SkeletonRegion loadingLabel={t('common.loading')}><Skeleton className="h-5 w-24" /></SkeletonRegion>
            )}
            <p className="type-body-strong text-ochra tabular-nums" aria-live="polite">
              {balance?.data && !balance.error && t('parts.balance', { points: numbers.format(balance.data.balance) })}
            </p>
          </div>
          {balance?.error && (
            <Alert kind="error">
              <span>{t('parts.balanceError')}</span>
              {balance.error.requestId && <span>{t('common.requestId', { id: balance.error.requestId })}</span>}
              <Button variant="link" onClick={balance.reload} disabled={balance.loading}>{t('common.retry')}</Button>
            </Alert>
          )}
          {error && (
            <Alert kind="error">
              <span>{errorText(t, error)}</span>
              {error.requestId && <span>{t('common.requestId', { id: error.requestId })}</span>}
              <Button variant="link" onClick={reload} disabled={loading}>{t('common.retry')}</Button>
            </Alert>
          )}
          {loading && !data && !error && (
            <SkeletonRegion loadingLabel={t('common.loading')} className={grid}>
              {[1, 2, 3].map((index) => (
                <div key={index} className={card}>
                  <Skeleton className="h-6 w-3/4" />
                  <Skeleton className="h-5 w-12" />
                  <Skeleton className="h-6 w-16" />
                  <Skeleton className="h-11 w-full" />
                </div>
              ))}
            </SkeletonRegion>
          )}
          {!error && data?.length === 0 && (
            <p className="type-body border-y border-ink-faint py-6 text-center text-ink-soft">{t('parts.empty')}</p>
          )}
          {!!data?.length && (
            <div className={grid}>
              {data.map((part) => (
                <PartCard key={part.id} part={part} name={partName(part, lang)}
                  price={t('parts.price', { points: numbers.format(part.price) })}
                  disabled={purchaseDisabled} buying={busy === part.id} onBuy={() => void buy(part)} />
              ))}
            </div>
          )}
        </div>
      </div>
      <Toast notification={notification} dismissLabel={t('parts.dismiss')} onDismiss={(id) => {
        setPurchaseError((current) => current?.id === id ? undefined : current)
        setPurchased((current) => current?.id === id ? undefined : current)
      }} />
    </>
  )
}
