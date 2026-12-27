import { useId, useRef, useState, type MouseEvent, type ReactNode, type Ref } from 'react'
import { Check, CircleCheck, LogOut, Pencil, Plus, Shirt, Store, X } from 'lucide-react'
import { Link, useNavigate, useSearchParams } from 'react-router'
import { PageHeader } from '@/components/page'
import { Alert } from '@/components/vedute/alert'
import { Button } from '@/components/vedute/button'
import { Companion } from '@/components/vedute/companion/companion'
import { partImage } from '@/components/vedute/companion/part-images'
import { slots, type Outfit, type Slot } from '@/components/vedute/companion/parts-index'
import { ConfirmDialog } from '@/components/vedute/confirm-dialog'
import { Skeleton, SkeletonRegion } from '@/components/vedute/skeleton'
import { StatusChip } from '@/components/vedute/status-chip'
import { Tabs, TabsContent, TabsList, TabsTrigger } from '@/components/vedute/tabs'
import { Toast, type ToastNotification } from '@/components/vedute/toast'
import { categoryLabels, partName, type PartView } from '@/components/vedute/companion/part'
import { errorText, useI18n, type TFunction } from '@/i18n'
import { api, isApiError } from '@/lib/api'
import { activeNumber, bare, canWear, lookFrom, outfitNumbers, sameOutfit, useOutfits, wearable, type OutfitView } from './outfits'
import './companion.css'

const frame = 'border border-ink-faint bg-paper'
const figure = 'h-80 w-full md:h-96 lg:h-120'

function failureText(t: TFunction, error: unknown) {
  const message = errorText(t, error)
  // The student can act on a refusal; only faults need a code to report.
  return isApiError(error) && error.requestId && error.status >= 500
    ? `${message} ${t('common.requestId', { id: error.requestId })}`
    : message
}

export function CompanionPage({ dressing = false }: { dressing?: boolean }) {
  const { t } = useI18n()
  const { data, error, loading, reload } = useOutfits()

  return (
    <>
      <PageHeader title={t('shell.area.student.companion')} description={t('companion.description')} />
      {error && (
        <Alert kind="error" className="mb-4">
          <span>{errorText(t, error)}</span>
          {error.requestId && <span>{t('common.requestId', { id: error.requestId })}</span>}
          <Button variant="link" onClick={reload} disabled={loading}>{t('common.retry')}</Button>
        </Alert>
      )}
      {!data && !error && (
        <SkeletonRegion loadingLabel={t('common.loading')} className={`${frame} space-y-4 p-3 md:p-4`}>
          <Skeleton className="h-11 w-60 max-w-full" />
          <Skeleton className={figure} />
          <Skeleton className="h-11 w-full" />
        </SkeletonRegion>
      )}
      {data && (dressing ? <DressingRoom {...data} reloadParts={reload} /> : <Looks {...data} />)}
    </>
  )
}

/** The outfit tabs with the page's actions beside them; everything about the chosen outfit is in the one panel. */
function LookTabs({ ref, look, active, onLook, actions, children }: {
  ref?: Ref<HTMLDivElement>
  look: number
  /** The outfit to mark as in use, where the page shows it. */
  active?: number
  onLook: (look: number) => void
  actions: ReactNode
  children: ReactNode
}) {
  const { t } = useI18n()
  return (
    <Tabs ref={ref} value={String(look)} onValueChange={(value) => onLook(Number(value))} className={`${frame} scroll-mt-20 gap-3 p-3 md:p-4`}>
      <div className="flex flex-col items-center gap-3 md:flex-row md:flex-wrap md:justify-between">
        <TabsList aria-label={t('companion.looks')}>
          {outfitNumbers.map((number) => (
            // On a phone the mark goes under the name, so three long names still fit beside each other.
            <TabsTrigger key={number} value={String(number)} 
              className={active === undefined ? undefined : 'flex-col justify-start gap-1 self-stretch md:flex-row md:justify-center md:gap-1.5'}>
              {t('companion.look', { number })}
              {number === active && <>{' '}<StatusChip tone="active">{t('companion.active')}</StatusChip></>}
            </TabsTrigger>
          ))}
        </TabsList>
        <div className="flex flex-wrap justify-center gap-2 md:ml-auto">{actions}</div>
      </div>
      <TabsContent value={String(look)} className="space-y-3">{children}</TabsContent>
    </Tabs>
  )
}

function Looks({ outfits, parts }: { outfits: OutfitView[]; parts: PartView[] }) {
  const { t, lang } = useI18n()
  const [params, setParams] = useSearchParams()
  /** The outfit put in use here, until the page is opened again. */
  const [chosen, setChosen] = useState<number>()
  const active = chosen ?? activeNumber(outfits)
  const look = lookFrom(params, active)
  const outfit = wearable(outfits.find(({ number }) => number === look) ?? bare, parts)
  const [activating, setActivating] = useState(false)
  const [notification, setNotification] = useState<ToastNotification | null>(null)
  const ids = useRef(0)

  async function activate() {
    setActivating(true)
    setNotification(null)
    try {
      await api.put(`/api/outfits/${look}/active`)
      setChosen(look)
      setNotification({ id: ++ids.current, kind: 'success', message: t('companion.activated', { number: look }) })
    } catch (error) {
      setNotification({ id: ++ids.current, kind: 'error', message: failureText(t, error) })
    } finally {
      setActivating(false)
    }
  }

  return (
    <LookTabs look={look} active={active} onLook={(next) => setParams({ look: String(next) }, { replace: true })}
      actions={(
        <>
          <Button variant="quiet" disabled={activating || look === active} onClick={() => void activate()}>
            <CircleCheck aria-hidden="true" />{t('companion.activate')}
          </Button>
          <Button asChild><Link to={`/companion/dress?look=${look}`}>{t('companion.edit')}<Pencil aria-hidden="true" /></Link></Button>
        </>
      )}>
      <Companion outfit={outfit} className={figure} />
      <ul aria-label={t('companion.worn')} className="grid grid-cols-2 gap-2 lg:grid-cols-4">
        {slots.map((slot) => {
          const part = parts.find(({ id }) => id === outfit[slot])
          const image = part && partImage(part.id)
          return (
            <li key={slot} className="flex min-w-0 items-center gap-3 border border-ink-faint bg-surface p-2">
              <div className="grid size-12 shrink-0 place-items-center bg-paper-deep" aria-hidden="true">
                {image ? <img src={image} alt="" width={512} height={512} className="size-full object-contain" />
                  : <Shirt className="size-5 text-ink-soft" />}
              </div>
              <div className="min-w-0">
                <p className="type-note text-ink-soft">{t(categoryLabels[slot])}</p>
                <p className={part ? 'type-body-strong wrap-anywhere' : 'type-body text-ink-soft'}>
                  {part ? partName(part, lang) : t('companion.empty')}
                </p>
              </div>
            </li>
          )
        })}
      </ul>
      <Toast notification={notification} dismissLabel={t('companion.dismiss')}
        onDismiss={(id) => setNotification((current) => current?.id === id ? null : current)} />
    </LookTabs>
  )
}

function DressingRoom({ outfits, parts, reloadParts }: { outfits: OutfitView[]; parts: PartView[]; reloadParts: () => void }) {
  const { t, lang } = useI18n()
  const navigate = useNavigate()
  const [params, setParams] = useSearchParams()
  const look = lookFrom(params, activeNumber(outfits))
  /** Changes not saved yet, per outfit, so looking at another one loses nothing. */
  const [drafts, setDrafts] = useState<Partial<Record<number, Outfit>>>({})
  /** What the server answered to a save, until the page is opened again. */
  const [saved, setSaved] = useState<Partial<Record<number, OutfitView>>>({})
  const [saving, setSaving] = useState(false)
  const [notification, setNotification] = useState<ToastNotification | null>(null)
  const [effect, setEffect] = useState<{ id: number; kind: 'worn' | 'saved' }>()
  const [leaving, setLeaving] = useState<string>()
  const panel = useRef<HTMLDivElement>(null)
  const ids = useRef(0)
  const list = new Intl.ListFormat(lang)

  const savedOutfit = (number: number) => wearable(saved[number] ?? outfits.find((outfit) => outfit.number === number) ?? bare, parts)
  const shownOutfit = (number: number) => wearable(drafts[number] ?? savedOutfit(number), parts)
  const outfit = shownOutfit(look)
  const unsaved = outfitNumbers.filter((number) => !sameOutfit(shownOutfit(number), savedOutfit(number)))
  const worn = slots.flatMap((slot) => parts.find(({ id }) => id === outfit[slot]) ?? [])

  function wear(slot: Slot, id: string | null) {
    setDrafts((current) => ({ ...current, [look]: { ...outfit, [slot]: id } }))
    setNotification(null)
    setEffect(id ? { id: ++ids.current, kind: 'worn' } : undefined)
    // The parts are below the figure; scroll back so the change and 儲存 can be seen.
    panel.current?.scrollIntoView({ block: 'nearest' })
  }

  function clear() {
    const before = outfit
    setDrafts((current) => ({ ...current, [look]: bare }))
    setEffect(undefined)
    setNotification({
      id: ++ids.current, kind: 'info', message: t('companion.cleared'),
      action: {
        label: t('companion.undo'),
        onClick: () => {
          setDrafts((current) => ({ ...current, [look]: before }))
          setNotification(null)
        },
      },
    })
  }

  async function save() {
    setSaving(true)
    setNotification(null)
    try {
      const answer = await api.put<OutfitView>(`/api/outfits/${look}`, outfit)
      setSaved((current) => ({ ...current, [look]: answer }))
      setEffect({ id: ++ids.current, kind: 'saved' })
      setNotification({ id: ++ids.current, kind: 'success', message: t('companion.saved', { number: look }) })
    } catch (error) {
      setNotification({ id: ++ids.current, kind: 'error', message: failureText(t, error) })
      reloadParts()
    } finally {
      setSaving(false)
    }
  }

  function leave(event: MouseEvent, to: string) {
    if (!unsaved.length) return
    event.preventDefault()
    setLeaving(to)
  }

  const exit = `/companion?look=${look}`
  return (
    <>
      <LookTabs ref={panel} look={look}
        onLook={(next) => {
          setParams({ look: String(next) }, { replace: true })
          setNotification(null)
          setEffect(undefined)
        }}
        actions={(
          <>
            <Button variant="quiet" asChild>
              <Link to={exit} onClick={(event) => leave(event, exit)}><LogOut aria-hidden="true" />{t('companion.exit')}</Link>
            </Button>
            <Button variant="quiet" disabled={!worn.length || saving} onClick={clear}><X aria-hidden="true" />{t('companion.clear')}</Button>
            <Button disabled={saving || !unsaved.includes(look)} onClick={() => void save()}>
              {t(saving ? 'companion.saving' : 'companion.save')}<Check aria-hidden="true" />
            </Button>
          </>
        )}>
        <div className="relative">
          <Companion outfit={outfit} turnOnChange celebration={effect?.kind === 'saved' ? effect.id : 0} className={figure} />
          {effect && <span key={effect.id} className="vedute-dress-effect" data-effect={effect.kind} aria-hidden="true" />}
        </div>
        <div className="flex flex-wrap items-baseline justify-center gap-x-4 gap-y-1 text-center">
          <p className="type-note text-ink-soft" aria-live="polite">
            {worn.length ? t('companion.wearing', { parts: list.format(worn.map((part) => partName(part, lang))) }) : t('companion.nothing')}
          </p>
          {unsaved.includes(look) && <p className="type-note text-ochra">{t('companion.unsaved')}</p>}
        </div>
      </LookTabs>

      <Tabs defaultValue="clothes" className="gap-0 border border-t-0 border-ink-faint bg-paper">
        <div className="flex px-3">
          <TabsList aria-label={t('companion.categories')}>
            {slots.map((slot) => <TabsTrigger key={slot} value={slot}>{t(categoryLabels[slot])}</TabsTrigger>)}
          </TabsList>
        </div>
        {slots.map((slot) => {
          const owned = parts.filter((part) => part.category === slot && canWear(part))
          return (
            <TabsContent key={slot} value={slot} className="space-y-3 border-t border-ink-faint bg-paper-deep p-3 md:p-4">
              {owned.length ? (
                <div className="grid grid-cols-2 gap-3 md:grid-cols-4 lg:grid-cols-6">
                  {owned.map((part) => (
                    <WardrobeCard key={part.id} part={part} name={partName(part, lang)} worn={outfit[slot] === part.id} disabled={saving}
                      onToggle={() => wear(slot, outfit[slot] === part.id ? null : part.id)} />
                  ))}
                </div>
              ) : <p className="type-body text-ink-soft">{t('companion.noneOwned')}</p>}
              <Button variant="link" asChild>
                <Link to="/parts" onClick={(event) => leave(event, '/parts')}><Store aria-hidden="true" />{t('companion.more')}</Link>
              </Button>
            </TabsContent>
          )
        })}
      </Tabs>

      <ConfirmDialog open={leaving !== undefined} onOpenChange={(open) => { if (!open) setLeaving(undefined) }}
        title={t('companion.leaveTitle')}
        description={t('companion.leaveBody', { looks: list.format(unsaved.map((number) => t('companion.look', { number }))) })}
        confirmLabel={t('companion.leave')} onConfirm={() => { if (leaving) void navigate(leaving) }} />
      <Toast notification={notification} dismissLabel={t('companion.dismiss')}
        onDismiss={(id) => setNotification((current) => current?.id === id ? null : current)} />
    </>
  )
}

/** The same button stays in place when a part is put on or taken off, so keyboard focus does too. */
function WardrobeCard({ part, name, worn, disabled, onToggle }: {
  part: PartView
  name: string
  worn: boolean
  disabled: boolean
  onToggle: () => void
}) {
  const { t } = useI18n()
  const titleId = useId()
  return (
    <section aria-labelledby={titleId}
      className={`flex min-w-0 flex-col items-center gap-2 rounded-xs border p-3 text-center ${worn ? 'border-aerugo bg-aerugo-wash' : 'border-ink-faint bg-paper'}`}>
      <img src={partImage(part.id)} alt="" width={512} height={512} className="aspect-square w-full max-w-28 object-contain" />
      <h3 id={titleId} className={`type-body-strong wrap-anywhere ${worn ? 'text-aerugo' : ''}`}>{name}</h3>
      <Button variant="quiet" className="mt-auto w-full" aria-describedby={titleId} disabled={disabled} onClick={onToggle}>
        {worn ? <>{t('companion.remove')}<X aria-hidden="true" /></> : <>{t('companion.equip')}<Plus aria-hidden="true" /></>}
      </Button>
    </section>
  )
}
