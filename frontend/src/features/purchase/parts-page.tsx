import { useContext, useId, useRef, useState } from 'react'
import { CircleCheck, Coins, Shirt, X } from 'lucide-react'
import { PageHeader } from '@/components/page'
import { Alert } from '@/components/vedute/alert'
import { Button } from '@/components/vedute/button'
import { Companion, CompanionStill } from '@/components/vedute/companion/companion'
import { partImage } from '@/components/vedute/companion/part-images'
import { defaultOutfit, isPart, slots, type Slot } from '@/components/vedute/companion/parts-index'
import { ConfirmDialog } from '@/components/vedute/confirm-dialog'
import { StudentPointsContext } from '@/components/vedute/shell/shell-context'
import { Skeleton, SkeletonRegion } from '@/components/vedute/skeleton'
import { Tabs, TabsContent, TabsList, TabsTrigger } from '@/components/vedute/tabs'
import { Toast, type ToastNotification } from '@/components/vedute/toast'
import { errorText, useI18n } from '@/i18n'
import { api, isApiError } from '@/lib/api'
import { useFetch } from '@/lib/use-fetch'

import { partName, type PartView } from './part'
import './parts.css'

const grid = 'grid grid-cols-2 gap-3 xl:grid-cols-3'
const card = 'vedute-part flex min-w-0 flex-col items-center gap-2 rounded-xs border p-3 text-center'
const figure = 'h-80 w-full md:h-100 lg:h-136'
const categoryLabels = { clothes: 'companion.clothes', shoes: 'companion.shoes', accessory: 'companion.accessories', hat: 'companion.hats' } as const
const slot = 'type-body-strong mt-auto flex min-h-11 w-full items-center justify-center gap-2 px-3'

/**
 * 每張卡片的版面相同：縮圖、名稱、試穿＋底部 44 高的一格。能兌換的一律是寫著所需點數的解鎖鈕，
 * 點數夠不夠等按下去在視窗裡說明；已擁有、已停止兌換是同尺寸的框。
 * 能兌換的卡片用赭金框與赭金薄染最醒目，已擁有退成紙底銅綠框。
 */
function PartCard({ part, name, price, disabled, buying, unlocked, trying, onTry, onBuy }: {
  part: PartView
  name: string
  price: string
  disabled: boolean
  buying: boolean
  /** 剛解鎖成功，播放一次揭幕特效。 */
  unlocked: boolean
  trying: boolean
  onTry: () => void
  onBuy: () => void
}) {
  const { t } = useI18n()
  const titleId = useId()
  const image = partImage(part.id)
  const tone = part.owned
    ? 'border-aerugo bg-paper'
    : part.enabled ? 'border-ochra-graphic bg-ochra-wash' : 'border-ink-faint bg-paper'

  return (
    <section id={`part-${part.id}`} tabIndex={-1} aria-labelledby={titleId}
      data-unlocked={unlocked ? '' : undefined} className={`${card} ${tone} outline-none`}>
      <div className="vedute-part-frame relative grid aspect-square w-full max-w-40 place-items-center">
        {image && <img src={image} alt="" width={512} height={512} className="vedute-part-picture relative size-full object-contain" />}
      </div>
      <h3 id={titleId} className={`type-body-strong wrap-anywhere ${part.owned ? 'text-aerugo' : ''}`}>{name}</h3>
      {isPart(part.category, part.id) && (
        <Button variant="quiet" className="mt-auto w-full" aria-describedby={titleId} onClick={onTry}>
          {trying ? <>{t('companion.remove')}<X aria-hidden="true" /></> : <>{t('parts.tryOn')}<Shirt aria-hidden="true" /></>}
        </Button>
      )}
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
  const [category, setCategory] = useState<Slot>('clothes')
  const [tried, setTried] = useState<Partial<Record<Slot, string>>>({})
  /** 已看過特效的兌換結果：切換頁籤會重新掛上卡片，不能再播一次。 */
  const [celebrated, setCelebrated] = useState<number>()
  const fitting = useRef<HTMLDivElement>(null)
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

  function tryOn(part: PartView) {
    setTried((current) => ({ ...current, [part.category]: current[part.category] === part.id ? undefined : part.id }))
    // 手機的角色在商品上方，捲回來才看得到換上的樣子。
    fitting.current?.scrollIntoView({ block: 'nearest' })
  }

  function stopTrying() {
    setTried({})
    // 按鈕按下後就消失，焦點留在角色這一區，不掉回頁首。
    fitting.current?.focus({ preventScroll: true })
  }

  const categories = slots.filter((name) => data?.some((part) => part.category === name))
  const shownCategory = categories.includes(category) ? category : categories[0]
  const triedParts = data?.filter((part) => tried[part.category] === part.id) ?? []
  const outfit = { ...defaultOutfit }
  for (const part of triedParts) outfit[part.category] = part.id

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
        <div ref={fitting} tabIndex={-1} className="flex scroll-mt-20 flex-col items-center justify-center p-4 outline-none md:order-last lg:col-span-2">
          {triedParts.length ? (
            <Companion outfit={outfit} turnOnChange className={figure} />
          ) : (
            <CompanionStill alt={t('companion.base')} className={figure} />
          )}
          {/* 平板與桌機先留好一行說明與按鈕的高度，開始、結束試穿時版面不變；手機不留，免得角色下方空一塊。 */}
          <div className={`flex flex-col items-center gap-3 md:mt-3 md:min-h-20 ${triedParts.length ? 'mt-3' : ''}`}>
            <p className="type-note text-center text-ink-soft" aria-live="polite">
              {triedParts.length > 0 && t('parts.trying', { parts: new Intl.ListFormat(lang).format(triedParts.map((part) => partName(part, lang))) })}
            </p>
            {triedParts.length > 0 && <Button variant="quiet" onClick={stopTrying}>{t('parts.stopTrying')}</Button>}
          </div>
        </div>
        <div className="min-w-0 space-y-4 border-t border-ink-faint bg-paper-deep p-3 md:border-t-0 md:border-r md:p-4 lg:col-span-3 lg:p-6">
          <div className="flex flex-wrap items-baseline justify-between gap-2">
            <h2 className="type-h2">{t('companion.store')}</h2>
            {balance?.loading && !balance.data && (
              <SkeletonRegion loadingLabel={t('common.loading')}><Skeleton className="h-5 w-24" /></SkeletonRegion>
            )}
            <div className="relative">
              <p className="type-body-strong text-ochra tabular-nums" aria-live="polite">
                {balance?.data && !balance.error && t('parts.balance', { points: numbers.format(balance.data.balance) })}
              </p>
              {purchased && purchased.part.price > 0 && (
                <span key={purchased.id} className="vedute-points-spent type-body-strong tabular-nums" aria-hidden="true">
                  −{numbers.format(purchased.part.price)}
                </span>
              )}
            </div>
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
                  <Skeleton className="aspect-square w-full max-w-40" />
                  <Skeleton className="h-6 w-3/4" />
                  <Skeleton className="h-11 w-full" />
                  <Skeleton className="h-11 w-full" />
                </div>
              ))}
            </SkeletonRegion>
          )}
          {!error && data?.length === 0 && (
            <p className="type-body border-y border-ink-faint py-6 text-center text-ink-soft">{t('parts.empty')}</p>
          )}
          {shownCategory && (
            <Tabs value={shownCategory} onValueChange={(value) => { setCategory(value as Slot); setCelebrated(purchased?.id) }} className="gap-4">
              <TabsList aria-label={t('companion.categories')}>
                {categories.map((name) => <TabsTrigger key={name} value={name}>{t(categoryLabels[name])}</TabsTrigger>)}
              </TabsList>
              {categories.map((name) => (
                <TabsContent key={name} value={name} className={grid}>
                  {data?.filter((part) => part.category === name).map((part) => (
                    <PartCard key={part.id} part={part} name={partName(part, lang)}
                      price={t('parts.price', { points: numbers.format(part.price) })}
                      disabled={purchaseDisabled} buying={busy === part.id}
                      unlocked={part.owned && purchased?.part.id === part.id && purchased.id !== celebrated}
                      trying={tried[part.category] === part.id} onTry={() => tryOn(part)} onBuy={() => ask(part)} />
                  ))}
                </TabsContent>
              ))}
            </Tabs>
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
