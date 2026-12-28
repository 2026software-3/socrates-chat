import { useCallback, useMemo, useState, useSyncExternalStore, type ReactNode } from 'react'
import { useLocation, useNavigate } from 'react-router'
import { SpotlightGuide } from '@/components/vedute/guide/spotlight-guide'
import { guideAction, guideTargets } from '@/components/vedute/guide/targets'
import { Toast, type ToastNotification } from '@/components/vedute/toast'
import { useT, type MessageKey } from '@/i18n'
import { api } from '@/lib/api'
import type { Conversation, Me, Page } from '@/lib/types'
import { useServerResource } from '@/lib/use-server-resource'

const TOTAL = 3

/** 畫面上有什麼就指什麼；名稱是頁面元件上的 `data-guide`。 */
const STEPS = {
  classroom: { step: 1, title: 'onboarding.classroom.title', body: 'onboarding.classroom.body' },
  'practice-link': { step: 1, title: 'onboarding.noClassroom.title', body: 'onboarding.noClassroom.body' },
  topic: { step: 2, title: 'onboarding.topic.title', body: 'onboarding.topic.body' },
  'no-topic': { step: 2, title: 'onboarding.noTopic.title', body: 'onboarding.noTopic.body' },
  composer: { step: 3, title: 'onboarding.reply.title', body: 'onboarding.reply.body' },
} satisfies Record<string, { step: number; title: MessageKey; body: MessageKey }>

type StepName = keyof typeof STEPS
const STEP_NAMES = Object.keys(STEPS) as StepName[]
/** 指引會走過的頁面；去了別的地方就結束，之後打開舊對話才不會跳出最後一步。 */
const ON_THE_WAY = /^\/($|classrooms\/|topics\/|practice(\/|$)|conversations\/)/
/** 抽屜、平面圖或確認對話框開著時先不出現。 */
const BLOCKING = '[aria-modal="true"], [role="alertdialog"]'

function visibleStep(): StepName | null {
  if (document.querySelector(BLOCKING)) return null
  return STEP_NAMES.find((name) => document.querySelector(`[data-guide="${name}"]`)) ?? null
}

function watchPage(notify: () => void) {
  const observer = new MutationObserver(notify)
  observer.observe(document.body, { subtree: true, childList: true, attributes: true, attributeFilter: ['data-guide', 'aria-modal', 'role'] })
  return () => observer.disconnect()
}
const watchNothing = () => () => {}

/** 略過只記在這個瀏覽器；鍵值帶帳號 id，共用電腦的人不會互相影響。 */
const skippedKey = (accountId: string) => `onboarding-skipped:${accountId}`

function hasSkipped(accountId: string) {
  try {
    return localStorage.getItem(skippedKey(accountId)) !== null
  } catch {
    return false
  }
}

function rememberSkip(accountId: string) {
  try {
    localStorage.setItem(skippedKey(accountId), '1')
  } catch {
    // localStorage 不可用（隱私模式等）：這次登入期間仍由元件狀態記住
  }
}

/** 帳號有沒有任何對話，含已封存；查詢失敗會丟錯，呼叫端當作不是首次。 */
async function hasConversation(path: string, signal: AbortSignal): Promise<boolean> {
  const pages = await Promise.all([path, `${path}&archived=true`].map((url) => api.get<Page<Conversation>>(url, signal)))
  return pages.some((page) => page.items.length > 0)
}

/** idle：沒在走指引；armed：等回到首頁；running：走指引中；talking：已經到對話頁。 */
type Phase = 'idle' | 'armed' | 'running' | 'talking'

/**
 * 學生的首次使用指引（docs/specs/decisions.md「首次使用指引」）。
 * 完成不另外記錄：有對話就不是首次。`replay` 從第 1 步重播，只有學生畫面才有。
 */
export function useOnboarding(me: Me, isStudentShell: boolean): { replay?: () => void; guide: ReactNode } {
  const t = useT()
  const navigate = useNavigate()
  const { pathname } = useLocation()
  const [phase, setPhase] = useState<Phase>('idle')
  const [skipped, setSkipped] = useState(() => hasSkipped(me.id))
  const [started, setStarted] = useState(false)
  const [notice, setNotice] = useState(false)
  /** 走過指引才掛通知的報讀區；一直掛著的話，每個學生頁都會多一個空的 alert。 */
  const [ran, setRan] = useState(false)

  const atHome = pathname === '/'
  const talking = pathname.startsWith('/conversations/')
  const eligible = me.roles.student && !me.roles.teacher && !me.roles.admin && !skipped && !started
  const lookup = useServerResource(phase === 'idle' && eligible && atHome ? '/api/conversations?limit=1' : null, hasConversation)

  if (lookup.data === true && !started) setStarted(true)
  if (phase === 'idle' && eligible && atHome && !lookup.loading && !lookup.error && lookup.data === false) setPhase('running')
  if (phase === 'armed' && atHome) setPhase('running')
  if (phase === 'running' && talking) setPhase('talking')
  if (phase === 'running' && !ON_THE_WAY.test(pathname)) setPhase('idle')
  // 離開對話就結束：對話已經建立，不再從第 1 步開始
  if (phase === 'talking' && !talking) setPhase('idle')

  const active = isStudentShell && (phase === 'running' || phase === 'talking')
  const name = useSyncExternalStore(active ? watchPage : watchNothing, useCallback(() => (active ? visibleStep() : null), [active]))

  if (name && !ran) setRan(true)

  function replay() {
    setNotice(false)
    setPhase('armed')
    if (atHome) window.scrollTo(0, 0)
    else void navigate('/')
  }

  function skip() {
    rememberSkip(me.id)
    setSkipped(true)
    setPhase('idle')
    setNotice(true)
  }

  function next() {
    if (name === 'no-topic') void navigate('/practice')
    else if (name) guideAction(guideTargets(name))?.click()
  }

  const toast = useMemo<ToastNotification | null>(
    () => (notice ? { id: 'onboarding-skipped', kind: 'info', message: t('onboarding.skipped') } : null),
    [notice, t],
  )
  const step = name ? STEPS[name] : undefined
  const guide = (
    <>
      {name && step ? (
        <SpotlightGuide
          key={`${pathname}:${name}`}
          target={name}
          also={name === 'composer' ? 'opening' : undefined}
          step={step.step}
          total={TOTAL}
          title={t(step.title)}
          body={t(step.body)}
          onBack={step.step === 2 ? () => void navigate('/') : undefined}
          onNext={step.step === 1 || name === 'no-topic' ? next : undefined}
          onSkip={step.step < TOTAL ? skip : undefined}
          onDone={step.step === TOTAL ? () => setPhase('idle') : undefined}
        />
      ) : null}
      {ran ? (
        <Toast
          notification={toast}
          dismissLabel={t('onboarding.dismiss')}
          onDismiss={() => setNotice(false)}
        />
      ) : null}
    </>
  )
  return { replay: isStudentShell ? replay : undefined, guide: isStudentShell ? guide : null }
}
