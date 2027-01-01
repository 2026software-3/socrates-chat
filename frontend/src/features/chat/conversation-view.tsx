import { wakeAiJobs } from '@/lib/ai-jobs-events'
import { AssistantRuntimeProvider, useAuiState, useLocalRuntime } from '@assistant-ui/react'
import { useCallback, useEffect, useMemo, useRef, useState, type RefObject } from 'react'
import { createPortal } from 'react-dom'
import { Link, useLocation, useNavigate } from 'react-router'
import { ArrowRight, ChartColumn, Eye, Flag, Network, X } from 'lucide-react'
import { Badge } from '@/components/ui/badge'
import { useConversationWorkspace } from '@/components/vedute/shell/shell-context'
import { Alert } from '@/components/vedute/alert'
import { Button as VeduteButton } from '@/components/vedute/button'
import { InfoHint } from '@/components/vedute/info-hint'
import { Toast, ToastSlot, type ToastNotification } from '@/components/vedute/toast'
import { MoreMenu } from '@/components/vedute/more-menu'
import { DialoguePortrait } from '@/features/chat/dialogue-portrait'
import { useMediaQuery } from '@/hooks/use-media-query'
import { createChatAdapter } from '@/features/chat/chat-adapter'
import { pickGuidingQuestion } from '@/features/chat/guiding-question'
import { dropUnsent, syncSavedThread, toThreadMessages } from '@/features/chat/saved-thread'
import { useChatDraft } from '@/lib/use-chat-draft'
import { useMessageSource } from '@/features/chat/use-message-source'
import type { RealtimeHost } from '@/features/chat/voice/realtime/use-realtime-voice'
import { createVoiceTurns } from '@/features/chat/voice/realtime/voice-turn'
import type { RecognitionSource } from '@/features/chat/voice/recognizer'
import { roundsOf } from '@/features/chat/argument-tree'
import { ChatThread } from '@/features/chat/chat-thread'
import { createEditHandoff, MessageEditProvider, useMessageEdit } from '@/features/chat/message-edit-context'
import { DiscussionCompleted, EndConfirmation } from '@/features/chat/dialogue-end-dialogs'
import { RadarPanel } from '@/features/chat/radar-panel'
import { SummaryPanel } from '@/features/chat/summary-panel'
import type { OnDeviceTranslations } from '@/lib/use-on-device-translation'
import { RecommendationsPanel } from '@/features/chat/recommendations-panel'
import { translate, useI18n, useT } from '@/i18n'
import { DEFAULT_LANG, isLang } from '@/i18n/define'
import { markAiUsageStale } from '@/lib/ai-usage-events'
import { api } from '@/lib/api'
import { roundFromHash } from '@/lib/round-hash'
import { useServerResource } from '@/lib/use-server-resource'
import type { ConversationDetail, ConversationStatus } from '@/lib/types'

function showSummary(element: HTMLElement) {
  element.scrollIntoView?.({ block: 'start' })
  element.focus({ preventScroll: true })
}

export type SummaryTiming = { pollMs?: number; maxPollMs?: number }

export function ConversationView({ detail, pollMs, maxPollMs }: { detail: ConversationDetail } & SummaryTiming) {
  const t = useT()
  const [loaded] = useState(detail)
  const [status, setStatus] = useState<ConversationStatus>(detail.status)
  const ended = status === 'ended'
  const [voiceRefresh, setVoiceRefresh] = useState(0)
  const [suggestEnd, setSuggestEnd] = useState(detail.suggest_end)
  const [guidanceDismissed, setGuidanceDismissed] = useState(false)
  const endTrigger = useRef<HTMLButtonElement>(null)
  const [ending, setEnding] = useState(false)
  const [endError, setEndError] = useState<unknown>()
  const [completionOpen, setCompletionOpen] = useState(false)
  const [unsentNotice, setUnsentNotice] = useState(false)
  const [keptLastId, setKeptLastId] = useState<string>()
  const [hasClosingRemark, setHasClosingRemark] = useState(detail.messages.at(-1)?.question_type === 'wrap_up')
  // 後端沒算回合的學生訊息（被打斷、沒聽到回覆的接話）：標題列的回合數要扣掉它們
  const [uncounted, setUncounted] = useState(() => uncountedMessages(detail))

  const messageSource = useMessageSource()
  const { lang } = useI18n()
  const language = useLatestLanguage(lang)

  const voiceTurns = useMemo(() => createVoiceTurns(), [])
  const editHandoff = useMemo(() => createEditHandoff(), [])

  const adapter = useMemo(
    () =>
      createChatAdapter({
        conversationId: loaded.id,
        takeSource: messageSource.take,
        takeLanguage: language.take,
        takeVoiceTurn: voiceTurns.take,
        takeEdit: editHandoff.take,
        persistedIds: loaded.messages.filter((m) => m.role === 'student').map((m) => m.id),
        savedIds: loaded.messages.map((m) => m.id),
        onSent: (sent) => {
          if (sent.auto_ended) setStatus('ended')
        },
        onEnded: ({ unsent }) => {
          setStatus('ended')
          if (unsent) setUnsentNotice(true)
        },
        onDone: (done) => {
          setSuggestEnd(done.suggest_end)
          setHasClosingRemark(done.question_type === 'wrap_up' && Boolean(done.ended))
          // AI 的結束語：討論已結束、總結產生中
          if (done.ended) setStatus('ended')
        },
      }),
    [loaded, messageSource, language, voiceTurns, editHandoff],
  )
  const initialMessages = useMemo(() => toThreadMessages(loaded), [loaded])
  const runtime = useLocalRuntime(adapter, { initialMessages })
  useChatDraft(runtime, loaded.id, status === 'ended')

  const resumed = useRef(false)
  useEffect(() => {
    const last = loaded.messages.at(-1)
    if (resumed.current || loaded.status === 'ended' || !loaded.generating || last?.role !== 'student') return
    resumed.current = true
    runtime.thread.startRun({ parentId: last.id })
  }, [loaded, runtime])

  // 伺服器端即時語音支援繁中、英文與西文三語（見 docs/specs/cascade-voice-spike.md）
  const realtime = useMemo<RealtimeHost | undefined>(() => {
    if (!loaded.voice_realtime || !['zh-TW', 'en', 'es'].includes(loaded.language)) return undefined
    return {
      conversationId: loaded.id,
      language: lang,
      turns: voiceTurns,
      appendStudent(text, { followUp }) {
        if (followUp) setUncounted((n) => n + 1)
        runtime.thread.append({ role: 'user', content: [{ type: 'text', text }] })
      },
      onSettled() {
        markAiUsageStale()
        setVoiceRefresh((n) => n + 1)
      },
    }
  }, [loaded, lang, runtime, voiceTurns])

  // 新一輪補讀、結束討論或離開對話時，useServerResource 會取消上一份語音詳情。
  const refreshVoiceDetail = useCallback(async (_key: string, signal: AbortSignal) => {
    try {
      const d = await api.get<ConversationDetail>(`/api/conversations/${loaded.id}`, signal)
      if (signal.aborted) return
      setSuggestEnd(d.suggest_end)
      setHasClosingRemark(d.status === 'ended' && d.messages.at(-1)?.question_type === 'wrap_up')
      if (d.status === 'ended') setStatus('ended')
      const shown = runtime.thread.getState().messages
      // 語音對話送出的訊息沒有經過 adapter 拿到後端 ID；順序對得上時補上，之後才能編輯
      if (shown.length === d.messages.length && shown.every((m, i) => (m.role === 'user') === (d.messages[i]?.role === 'student'))) {
        adapter.adoptServerIds(shown.map((m, i) => [m.id, d.messages[i]!.id] as const))
      }
      setUncounted(uncountedMessages(d))
    } catch (e) {
      if (!signal.aborted) console.warn('[voice] could not refresh the conversation:', e)
    }
  }, [loaded.id, runtime, adapter])
  useServerResource(ended || voiceRefresh === 0 ? null : String(voiceRefresh), refreshVoiceDetail)

  // 編輯會刪掉之後的訊息，其中可能有沒算回合的接話：照後端改寫後的回合數重算要扣掉幾則
  const recountRounds = useCallback(() => {
    // 改寫後的訊息自己算一回合，所以先把扣除數壓在其他學生訊息的則數以內，避免等待時顯示負數。
    // 在 updater 裡讀對話串：這時 append 換上的分支才已生效
    setUncounted((n) => {
      const shownStudents = runtime.thread.getState().messages.filter((m) => m.role === 'user').length
      return Math.min(n, Math.max(0, shownStudents - 1))
    })
    api
      .get<ConversationDetail>(`/api/conversations/${loaded.id}`)
      .then((d) => setUncounted(uncountedMessages(d)))
      .catch((e: unknown) => console.warn('[edit] could not refresh the round count:', e))
  }, [loaded.id, runtime])

  const loadFinalDetail = useCallback(async (path: string, signal: AbortSignal) => {
    // 被拒絕的訊息不等補讀結果就移除，補讀失敗時也不會留在紀錄裡
    const refusedId = adapter.refusedId()
    if (refusedId !== undefined) dropUnsent(runtime, refusedId, adapter.serverIdOf, signal, setKeptLastId)
    const latest = await api.get<ConversationDetail>(path, signal)
    if (latest.status === 'ended' && !signal.aborted) syncSavedThread(runtime, latest, signal)
    return latest
  }, [runtime, adapter])

  // 同頁結束時才補讀最終詳情，並讓對話串與後端一致（可能在另一個分頁聊完）。失敗時可單獨重試，不影響總結。
  const needsFinalDetail = ended && loaded.status !== 'ended'
  const finalDetail = useServerResource(
    needsFinalDetail ? `/api/conversations/${detail.id}?language=${lang}` : null,
    loadFinalDetail,
  )
  const saved = detail.status === 'ended' ? detail : finalDetail.data
  const final = saved?.status === 'ended' ? saved : undefined
  const unsentToast = useMemo<ToastNotification | null>(
    () => unsentNotice ? { id: 'unsent', kind: 'error', message: t('chat.ended.unsent') } : null,
    [unsentNotice, t],
  )
  const messageEdit = useMessageEdit({
    conversationId: loaded.id,
    enabled: !ended && !detail.classroom_archived,
    adapter,
    runtime,
    handoff: editHandoff,
    takeLanguage: language.take,
    onEdited: recountRounds,
  })
  const desktop = useMediaQuery('(min-width: 1024px)', false)
  const activeFocusActions = useConversationWorkspace(ended ? 'read-only' : 'active')
  const viewport = useRef<HTMLDivElement>(null)
  const endedTitle = useRef<HTMLHeadingElement>(null)
  const endedSummary = useRef<HTMLElement>(null)
  const [radarDetail, setRadarDetail] = useState<HTMLElement | null>(null)
  const completionTarget = useRef<'review' | 'summary'>('review')
  const guidingQuestion = useMemo(
    () => pickGuidingQuestion(detail.id, detail.guiding_questions ?? []),
    [detail.id, detail.guiding_questions],
  )
  // 切換帳號語言時，總結重新載入會暫時卸載書單。只在這個對話頁重用譯文與進行中的翻譯。
  const [recommendationTranslations] = useState<OnDeviceTranslations>(() => new Map())
  const [summaryReady, setSummaryReady] = useState(false)
  const [realtimeLive, setRealtimeLive] = useState(false)
  const navigate = useNavigate()

  async function endDiscussion() {
    if (ending) return
    setEnding(true)
    setEndError(undefined)
    try {
      await api.post(`/api/conversations/${detail.id}/end`)
      wakeAiJobs()
      setStatus('ended')
      setCompletionOpen(true)
    } catch (e) {
      setEndError(e)
    } finally {
      setEnding(false)
    }
  }

  // 從邏輯樹返回時直接停在總結；只看進頁當下的網址
  const { hash } = useLocation()
  const returning = useRef(hash === '#summary' && detail.status === 'ended')
  const summaryRef = useCallback((element: HTMLElement | null) => {
    endedSummary.current = element
    if (!element || !returning.current) return
    returning.current = false
    showSummary(element)
  }, [])

  // 從邏輯樹的原句過來：依回合標出，不比對文字，因為原句的個資可能被遮住
  const round = useMemo(() => {
    const number = loaded.status === 'ended' ? roundFromHash(hash) : null
    const messages = number === null ? undefined : roundsOf(loaded.messages)[number - 1]
    return number !== null && messages ? { number, ids: messages.map((message) => message.id) } : undefined
  }, [loaded, hash])

  function goToSummary() {
    if (endedSummary.current) showSummary(endedSummary.current)
  }

  function reviewConversation() {
    if (viewport.current) viewport.current.scrollTop = 0
    if (document.scrollingElement) document.scrollingElement.scrollTop = 0
    endedTitle.current?.focus({ preventScroll: true })
  }

  function dismissCompletion(target: 'review' | 'summary') {
    completionTarget.current = target
    setCompletionOpen(false)
  }

  function restoreCompletionFocus() {
    if (completionTarget.current === 'summary') goToSummary()
    else reviewConversation()
  }

  const reportPath = `/complaint?conversation=${encodeURIComponent(detail.id)}`
  // 頁首「結束討論」旁：隱私鎖頭與「更多」（回報此對話的問題），輸入區因此只佔一列（#1025，2026-12-20）
  const showGuidance = !ended && suggestEnd && !guidanceDismissed
  const endControl = ended ? null : (
    // 鎖頭與更多是 44×44 圖示鈕，觸控區互相重疊 8 讓圖示靠近（留白 20）；結束討論與更多圖示的留白也約 20
    <div className="flex items-center">
      <div className="flex items-center -space-x-2">
      <InfoHint kind="privacy" standalone label={t('chat.privacyLabel')}>
        <span className="flex flex-col gap-2">
          <span>{t('chat.privacy')}</span>
          {realtimeLive ? <span>{t('voice.realtime.privacy')}</span> : null}
        </span>
      </InfoHint>
      <MoreMenu label={t('chat.more')} items={[{ label: t('complaints.report'), icon: Flag, onSelect: () => navigate(reportPath) }]} />
      </div>
      <span className="ms-1">
        <EndDiscussion ended={ended} suggestEnd={suggestEnd} showGuidance={showGuidance} trigger={endTrigger}
          pending={ending} error={endError}
          onClearError={() => setEndError(undefined)} onConfirm={endDiscussion} />
      </span>
    </div>
  )
  const report = (
    <VeduteButton variant="link" className="dialogue-report whitespace-normal" asChild>
      <Link to={reportPath}>{t('complaints.report')}</Link>
    </VeduteButton>
  )

  return (
    <AssistantRuntimeProvider runtime={runtime}>
      <MessageEditProvider value={messageEdit}>
      {desktop && activeFocusActions ? createPortal(endControl, activeFocusActions) : null}
      <div className={ended ? 'min-w-0' : 'contents'}>
      <div className={ended ? 'dialogue-workspace dialogue-ended-workspace min-h-0' : 'dialogue-workspace min-h-0 flex-1'}>
        <header data-guide-shell="" className="dialogue-topic min-w-0">
          <p className="type-note mb-3 hidden text-ink-soft lg:block">{t('chat.design.topic')}</p>
          <div className="dialogue-topic-main flex min-w-0 flex-col gap-1">
            <div className="flex flex-wrap items-center gap-2">
              <h1 ref={endedTitle} tabIndex={ended ? -1 : undefined} className="type-h3 text-ink wrap-anywhere lg:type-h1"><span aria-hidden="true" className="lg:hidden">{t('chat.design.topic')}: </span>{detail.title}</h1>
              {detail.title_pending && <small>{t('admin.dimensions.translationPending')}</small>}
              <Badge className="sr-only">{t(`chat.status.${status}`)}</Badge>
            </div>
          </div>
          {!ended && <div className="dialogue-end">{!desktop || !activeFocusActions ? endControl : null}</div>}
          <div className="dialogue-aside hidden min-h-0 flex-1 flex-col gap-4 lg:flex">
            <DialoguePortrait desktop={desktop} />
          </div>
        </header>

        <div className="dialogue-progress flex flex-wrap items-baseline gap-2">
          <RoundCount uncounted={uncounted} saved={final?.turn_count} />
          {ended && <span className="type-note text-ink-soft">{t('chat.end.readonlyShort')}</span>}
        </div>
        {showGuidance && (
          <Alert className="dialogue-suggest-end" data-testid="suggest-end">
            <div className="flex items-start gap-2">
              <div className="flex-1">
                <p className="font-medium">{t('chat.suggestEnd.title')}</p>
                <p id={SUGGEST_END_BODY_ID}>{t('chat.suggestEnd.body')}</p>
              </div>
              <VeduteButton variant="icon" aria-label={t('chat.suggestEnd.dismiss')} onClick={() => {
                setGuidanceDismissed(true)
                endTrigger.current?.focus({ preventScroll: true })
              }}>
                <X className="size-4" aria-hidden="true" />
              </VeduteButton>
            </div>
          </Alert>
        )}

        <ChatThread
          opening={guidingQuestion ?? translate(isLang(detail.language) ? detail.language : DEFAULT_LANG, 'chat.thread.start')}
          initialLastId={final ? final.messages.at(-1)?.id : keptLastId ?? loaded.messages.at(-1)?.id}
          showComposer={!ended}
          showUnanswered={final ? final.messages.at(-1)?.question_type !== 'wrap_up' : !hasClosingRemark}
          composerDisabled={ending}
          language={lang}
          onVoiceSource={(s: RecognitionSource) => messageSource.set(s)}
          realtime={realtime}
          onRealtimeLiveChange={setRealtimeLive}
          footer={!ended ? undefined : <div className="relative flex flex-col gap-2 border-t border-paper-deep pt-3 lg:mx-6 lg:mb-5 lg:flex-row lg:items-center lg:justify-between">
            <ToastSlot><Toast notification={unsentToast} dismissLabel={t('voice.dismiss')} onDismiss={() => setUnsentNotice(false)} /></ToastSlot>
            <p className="type-note text-ink-soft">{t('chat.ended.readonly')}</p>
            <VeduteButton variant="primary" onClick={goToSummary}>{t('chat.end.summary')}<ArrowRight aria-hidden /></VeduteButton>
          </div>}
          viewport={viewport}
          round={round}
        />
      </div>
        {ended ? (
          <section
            ref={summaryRef}
            tabIndex={-1}
            aria-label={t('chat.end.summary')}
            className="mx-auto flex w-full max-w-192 scroll-mt-18 flex-col gap-6 px-4 py-6 wrap-anywhere md:px-6 lg:grid lg:max-w-262 lg:grid-cols-[minmax(0,1fr)_--spacing(94)] lg:items-start lg:py-10"
          >
            <SummaryPanel
              conversationId={detail.id}
              conversationNumber={detail.conversation_number}
              topicTitle={detail.title}
              turnCount={final?.turn_count}
              onRetryDetail={needsFinalDetail && finalDetail.error !== undefined && !finalDetail.loading ? finalDetail.reload : undefined}
              classroomActivity={detail.activity_id != null}
              classroomName={detail.classroom_name}
              endedAt={saved?.ended_at}
              pollMs={pollMs}
              maxPollMs={maxPollMs}
              onReadyChange={setSummaryReady}
            />
            {summaryReady ? (
              <>
                <div className="min-w-0 empty:hidden"><RadarPanel conversationId={detail.id} pollMs={pollMs} maxPollMs={maxPollMs} detailsRef={setRadarDetail} /></div>
                <div className="min-w-0 empty:hidden lg:col-span-2">
                  <RecommendationsPanel
                    conversationId={detail.id}
                    sourceLanguage={final?.language}
                    translations={recommendationTranslations}
                    pollMs={pollMs}
                    maxPollMs={maxPollMs}
                  />
                </div>
              </>
            ) : null}
            <div className="flex min-w-0 flex-col gap-3 lg:col-span-2 lg:flex-row lg:flex-wrap lg:items-center lg:justify-end">
              <VeduteButton variant="quiet" className="whitespace-normal" onClick={reviewConversation}>
                <Eye aria-hidden />{t('chat.summary.reviewConversation')}
              </VeduteButton>
              <VeduteButton asChild variant="quiet">
                <Link to={`/conversations/${detail.id}/argument-tree`}><Network aria-hidden />{t('chat.tree.button')}</Link>
              </VeduteButton>
              {radarDetail ? (
                <VeduteButton variant="quiet" className="whitespace-normal" onClick={() => {
                  radarDetail.scrollIntoView({ block: 'center' })
                  radarDetail.focus({ preventScroll: true })
                }}>
                  <ChartColumn aria-hidden />{t('chat.summary.radarDetails')}
                </VeduteButton>
              ) : null}
              {report}
              {summaryReady ? (
                <VeduteButton asChild variant="primary" className="w-full lg:w-auto">
                  <Link to="/conversations">{t('chat.summary.backToConversations')}<ArrowRight aria-hidden /></Link>
                </VeduteButton>
              ) : null}
            </div>
          </section>
        ) : null}
      </div>
      {completionOpen && <DiscussionCompleted title={detail.title} onReview={() => dismissCompletion('review')}
        onSummary={() => dismissCompletion('summary')} onRestore={restoreCompletionFocus} />}
      </MessageEditProvider>
    </AssistantRuntimeProvider>
  )
}

/** 只比較同一份詳情，避免把補讀期間新送出的訊息當成沒算回合的接話。 */
function uncountedMessages(detail: ConversationDetail) {
  const students = detail.messages.filter((m) => m.role === 'student').length
  return Math.max(0, students - detail.turn_count)
}

/** 回合數扣掉後端沒計入的接話，並跟著對話串即時更新。 */
function RoundCount({ uncounted, saved }: { uncounted: number; saved?: number }) {
  const t = useT()
  const shown = useAuiState((s) => s.thread.messages.filter((m) => m.role === 'user').length) - uncounted
  const count = saved ?? shown
  return <span className="type-note text-ink-soft lg:type-h3 lg:font-medium">{t('chat.round', { count })}</span>
}

/** 「結束討論」按鈕以 aria-describedby 指向畫面上的說明；一頁只有一場對話。 */
const SUGGEST_END_BODY_ID = 'dialogue-suggest-end-body'

type EndProps = {
  ended: boolean
  suggestEnd: boolean
  showGuidance: boolean
  trigger: RefObject<HTMLButtonElement | null>
  pending: boolean
  error: unknown
  onClearError: () => void
  onConfirm: () => Promise<void>
}

function EndDiscussion({ ended, suggestEnd, showGuidance, trigger, pending, error, onClearError, onConfirm }: EndProps) {
  const t = useT()
  const running = useAuiState((s) => s.thread.isRunning)
  const [open, setOpen] = useState(false)

  if (ended) return null

  const endButton = (
    <VeduteButton
      variant={suggestEnd ? 'primary' : 'quiet'}
      ref={trigger}
      aria-describedby={showGuidance ? SUGGEST_END_BODY_ID : undefined}
      disabled={running || pending}
      onClick={() => {
        onClearError()
        setOpen(true)
      }}
    >
      {pending ? t('chat.end.ending') : t('chat.end.button')}
    </VeduteButton>
  )

  return (
    <>
      {endButton}
      <EndConfirmation
        open={open}
        onDismiss={() => setOpen(false)}
        onRestore={() => trigger.current?.focus({ preventScroll: true })}
        pending={pending}
        error={error}
        onConfirm={() => void onConfirm()}
      />
    </>
  )
}

/** 切換介面語言時不必重建 adapter。 */
function useLatestLanguage(lang: string) {
  const ref = useRef(lang)
  useEffect(() => {
    ref.current = lang
  }, [lang])
  return useMemo(() => ({ take: () => ref.current }), [])
}
