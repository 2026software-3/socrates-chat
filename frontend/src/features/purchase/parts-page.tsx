import { useContext, useId, useRef, useState } from 'react'
import { CircleCheck, Coins } from 'lucide-react'
import preview from '@/assets/socrates-preview.png'
import { PageHeader } from '@/components/page'
import { Alert } from '@/components/vedute/alert'
import { Button } from '@/components/vedute/button'
import { ConfirmDialog } from '@/components/vedute/confirm-dialog'
import { StudentPointsContext } from '@/components/vedute/shell/shell-context'
import { Skeleton, SkeletonRegion } from '@/components/vedute/skeleton'
import { Toast, type ToastNotification } from '@/components/vedute/toast'
import { errorText, useI18n } from '@/i18n'
import { api, isApiError } from '@/lib/api'
import { useFetch } from '@/lib/use-fetch'

import { partName, type PartView } from './part'

const grid = 'grid grid-cols-2 gap-3 md:grid-cols-1 lg:grid-cols-3'
const card = 'flex min-w-0 flex-col items-center gap-2 rounded-xs border p-3 text-center'
const slot = 'type-body-strong mt-auto flex min-h-11 w-full items-center justify-center gap-2 px-3'

/**
 * 每張卡片的版面相同：名稱＋底部 44 高的一格。能兌換的一律是寫著所需點數的解鎖鈕，
 * 點數夠不夠等按下去在視窗裡說明；已擁有、已停止兌換是同尺寸的框。
 * 能兌換的卡片用赭金框與赭金薄染最醒目，已擁有退成紙底銅綠框。
 */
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
  const tone = part.owned
    ? 'border-aerugo bg-paper'
    : part.enabled ? 'border-ochra-graphic bg-ochra-wash' : 'border-ink-faint bg-paper'

  return (
    <section id={`part-${part.id}`} tabIndex={-1} aria-labelledby={titleId} className={`${card} ${tone} outline-none`}>
      <h3 id={titleId} className={`type-body-strong wrap-anywhere ${part.owned ? 'text-aerugo' : ''}`}>{name}</h3>
      {part.owned ? (
        <p className={`${slot} border border-aerugo text-aerugo`}><CircleCheck className="size-5" aria-hidden="true" />{t('parts.owned')}</p>
      ) : !part.enabled ? (
        <p className={`${slot} border border-ink-faint bg-paper-deep text-ink-soft`}>{t('parts.retired')}</p>
      ) : (
        <Button className="mt-auto w-full tabular-nums" disabled={disabled} onClick={onBuy}
          aria-label={buying ? undefined : t('parts.unlockFor', { points: price })}>
          {buying ? t('parts.buying') : price}<Coins aria-hidden="true" />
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
  const [confirming, setConfirming] = useState<{ id: string; name: string; price: number; points?: number; blockedAtOpen: boolean }>()
  const results = useRef(0)
  const inFlight = useRef(false)
  const boughtId = useRef<string | undefined>(undefined)
  const numbers = new Intl.NumberFormat(lang)
  const purchaseDisabled = busy !== undefined || loading || !!error || !balance?.data || balance.loading || !!balance.error

  // `part` 是確認視窗當下顯示的商品，後端用它的價格比對，改價就擋下。
  async function buy(part: PartView) {
    if (inFlight.current || purchaseDisabled || !part.enabled || part.owned) return
    inFlight.current = true
    setBusy(part.id)
    setPurchaseError(undefined)
    setPurchased(undefined)
    try {
      const bought = await api.post<PartView>(`/api/parts/${encodeURIComponent(part.id)}/purchase`, { expected_price: part.price })
      setPurchased({ id: ++results.current, part: bought })
      boughtId.current = part.id
    } catch (error) {
      setPurchaseError({ id: ++results.current, error, part })
    } finally {
      reload()
      balance?.reload()
      inFlight.current = false
      setBusy(undefined)
      setConfirming(undefined)
    }
  }

  // 打開確認視窗時重新抓商品與餘額，視窗裡的價格與餘額一律以最新資料為準。
  function ask(part: PartView) {
    const known = balance?.data?.balance
    // 視窗的模式在打開時就決定：點數不足直接是「知道了」，不先閃一下確認內容。
    setConfirming({
      id: part.id, name: partName(part, lang), price: part.price, points: known,
      blockedAtOpen: known !== undefined && known < part.price,
    })
    reload()
    balance?.reload()
  }

  const points = balance?.data?.balance
  const short = (part: PartView) => points !== undefined && points < part.price
  const target = confirming ? data?.find((part) => part.id === confirming.id) : undefined
  const confirmable = !!target && target.enabled && !target.owned && !short(target)
  const settled = !loading && !balance?.loading
  const sep = lang === 'zh-TW' ? '' : ' '
  function reason(part: Pick<PartView, 'price' | 'enabled' | 'owned'> | undefined, have: number | undefined, name: string, shownPrice: number) {
    if (!part || !part.enabled) return { title: t('parts.blockedTitle'), body: t('parts.unavailable') }
    if (part.owned) return { title: t('parts.blockedTitle'), body: t('parts.alreadyOwned') }
    if (have === undefined || have >= part.price) return undefined
    const missing = t('parts.insufficientBody', {
      part: name, price: numbers.format(part.price), points: numbers.format(have), short: numbers.format(part.price - have),
    })
    return {
      title: t('parts.insufficientTitle'),
      body: part.price === shownPrice ? missing : `${t('parts.priceChanged', { points: numbers.format(part.price) })}${sep}${missing}`,
    }
  }
  // 重新讀取完才用最新資料判斷；打開時就不足的維持「知道了」，不會在讀完後變成可按的「解鎖」。
  let blocked = confirming && settled ? reason(target, points, confirming.name, confirming.price) : undefined
  if (confirming?.blockedAtOpen && !blocked) {
    blocked = reason({ price: confirming.price, enabled: true, owned: false }, confirming.points, confirming.name, confirming.price)
  }
  const priceNote = confirming && target && target.price !== confirming.price
    ? `${t('parts.priceChanged', { points: numbers.format(target.price) })}${sep}`
    : ''

  const failure = purchaseError?.error
  const code = isApiError(failure) ? failure.code : undefined
  const currentPart = purchaseError && !loading && !error
    ? data?.find((part) => part.id === purchaseError.part.id)
    : undefined
  const changedPrice = currentPart && currentPart.price !== purchaseError?.part.price
  let purchaseMessage = errorText(t, failure)
  if (code === 'not_found') {
    purchaseMessage = t('parts.unavailable')
  } else if (code === 'price_changed' && currentPart && changedPrice) {
    purchaseMessage = t('parts.priceChanged', { points: numbers.format(currentPart.price) })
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
                          disabled={purchaseDisabled} buying={busy === part.id} onBuy={() => ask(part)} />
              ))}
            </div>
          )}
        </div>
      </div>
      <ConfirmDialog
        open={confirming !== undefined}
        onOpenChange={(open) => { if (!open) setConfirming(undefined) }}
        title={blocked?.title ?? t('parts.confirmTitle', { part: confirming?.name ?? '' })}
        description={blocked?.body ?? `${priceNote}${t('parts.confirmBody', { points: numbers.format(target?.price ?? confirming?.price ?? 0) })}`}
        confirmLabel={blocked ? t('parts.acknowledge') : t('parts.buy')}
        acknowledgeOnly={!!blocked}
        pending={busy !== undefined}
        confirmDisabled={!blocked && (!confirmable || purchaseDisabled)}
        onConfirm={() => {
          if (blocked) setConfirming(undefined)
          else if (target) void buy(target)
        }}
        onCloseAutoFocus={(event) => {
          // 兌換成功後解鎖鈕會被「已擁有」取代，焦點改回到這張卡片，不回到即將消失的按鈕。
          const card = boughtId.current ? document.getElementById(`part-${boughtId.current}`) : null
          boughtId.current = undefined
          if (card) {
            event.preventDefault()
            card.focus()
          }
        }}
      >
        {/* 視窗蓋住頁面上的錯誤提示，餘額重新讀取失敗時在視窗裡說明並可重試，不顯示用舊餘額算的估算。 */}
        {balance?.error && !blocked ? (
          <span className="flex flex-wrap items-center gap-x-3 text-error">
            {t('parts.balanceError')}
            <Button variant="link" onClick={balance.reload} disabled={balance.loading}>{t('common.retry')}</Button>
          </span>
        ) : confirmable && target && points !== undefined && !blocked ? (
          <span className="text-ochra tabular-nums">
            {t('parts.confirmBalance', { from: numbers.format(points), to: numbers.format(points - target.price) })}
          </span>
        ) : null}
      </ConfirmDialog>
      <Toast notification={notification} dismissLabel={t('parts.dismiss')} onDismiss={(id) => {
        setPurchaseError((current) => current?.id === id ? undefined : current)
        setPurchased((current) => current?.id === id ? undefined : current)
      }} />
    </>
  )
}
