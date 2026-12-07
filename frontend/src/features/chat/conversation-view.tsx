import { wakeAiJobs } from '@/lib/ai-jobs-events'
import { AssistantRuntimeProvider, useAuiState, useLocalRuntime, type ThreadMessageLike } from '@assistant-ui/react'
import { useEffect, useMemo, useRef, useState } from 'react'
import { Link } from 'react-router'
import { Alert, AlertDescription, AlertTitle } from '@/components/ui/alert'
import { Badge } from '@/components/ui/badge'
import { Button } from '@/components/ui/button'
import { Lock } from 'lucide-react'
import { useFocusHeader } from '@/components/vedute/shell'
import { createChatAdapter } from '@/features/chat/chat-adapter'
import { pickGuidingQuestion } from '@/features/chat/guiding-question'
import { useMessageSource } from '@/features/chat/use-message-source'
import type { RealtimeHost } from '@/features/chat/voice/realtime/use-realtime-voice'
import { createVoiceTurns } from '@/features/chat/voice/realtime/voice-turn'
import type { RecognitionSource } from '@/features/chat/voice/recognizer'
import { ChatThread } from '@/features/chat/chat-thread'
import { ConfirmDialog } from '@/features/chat/confirm-dialog'
import { StageIndicator } from '@/features/chat/stage-indicator'
import { ArgumentTreePanel } from '@/features/chat/argument-tree-panel'
import { RadarPanel } from '@/features/chat/radar-panel'
import { SummaryPanel } from '@/features/chat/summary-panel'
import { RecommendationsPanel } from '@/features/chat/recommendations-panel'
import { translate, useI18n, useT } from '@/i18n'
import { DEFAULT_LANG, isLang } from '@/i18n/define'
import { markAiUsageStale } from '@/lib/ai-usage-events'
import { api } from '@/lib/api'
import type { ConversationDetail, ConversationStatus } from '@/lib/types'

export type SummaryTiming = { pollMs?: number; maxPollMs?: number }

function toInitialMessages(detail: ConversationDetail): ThreadMessageLike[] {
  return detail.messages.map((m) => ({
    id: m.id,
    role: m.role === 'student' ? 'user' : 'assistant',
    content: [{ type: 'text', text: m.content }],
    createdAt: new Date(m.created_at),
    ...(m.role === 'ai' ? { status: { type: 'complete', reason: 'stop' } as const } : {}),
  }))
}

export function ConversationView({ detail, pollMs, maxPollMs }: { detail: ConversationDetail } & SummaryTiming) {
  const t = useT()
  // 切換介面語言會重新載入詳情；用新的詳情重建對話串會打斷進行中的回覆，assistant-ui 也找不到原本的訊息而丟錯
  const [loaded] = useState(detail)
  const [status, setStatus] = useState<ConversationStatus>(detail.status)
  const [stage, setStage] = useState(detail.stage)
  const [suggestEnd, setSuggestEnd] = useState(detail.converge_ready)
  const [ending, setEnding] = useState(false)
  const [endError, setEndError] = useState<unknown>()
  const [uncounted, setUncounted] = useState(() =>
    Math.max(0, detail.messages.filter((m) => m.role === 'student').length - detail.turn_count),
  )

  const messageSource = useMessageSource()
  const { lang } = useI18n()
  const language = useLatestLanguage(lang)

  const voiceTurns = useMemo(() => createVoiceTurns(), [])

  const adapter = useMemo(
    () =>
      createChatAdapter({
        conversationId: loaded.id,
        takeSource: messageSource.take,
        takeLanguage: language.take,
        takeVoiceTurn: voiceTurns.take,
        persistedIds: loaded.messages.filter((m) => m.role === 'student').map((m) => m.id),
        onSent: (sent) => {
          if (sent.auto_ended) setStatus('ended')
        },
        onEnded: () => setStatus('ended'),
        onDone: (done) => {
          setStage(done.stage)
          setSuggestEnd(done.suggest_end)
          if (done.ended) setStatus('ended')
        },
      }),
    [loaded, messageSource, language, voiceTurns],
  )
  const initialMessages = useMemo(() => toInitialMessages(loaded), [loaded])
  const runtime = useLocalRuntime(adapter, { initialMessages })

  const resumed = useRef(false)
  useEffect(() => {
    const last = loaded.messages.at(-1)
    if (resumed.current || !loaded.generating || last?.role !== 'student') return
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
        api
          .get<ConversationDetail>(`/api/conversations/${loaded.id}`)
          .then((d) => {
            setStage(d.stage)
            setSuggestEnd(d.converge_ready)
            setStatus(d.status)
            const students = runtime.thread.getState().messages.filter((m) => m.role === 'user').length
            setUncounted(Math.max(0, students - d.turn_count))
          })
          .catch((e: unknown) => console.warn('[voice] could not refresh the conversation:', e))
      },
    }
  }, [loaded, lang, runtime, voiceTurns])

  const ended = status === 'ended'
  const guidingQuestion = useMemo(
    () => pickGuidingQuestion(detail.id, detail.guiding_questions ?? []),
    [detail.id, detail.guiding_questions],
  )
  const [summaryReady, setSummaryReady] = useState(false)

  async function endDiscussion() {
    if (ending) return
    setEnding(true)
    setEndError(undefined)
    try {
      await api.post(`/api/conversations/${detail.id}/end`)
      wakeAiJobs()
      setStatus('ended')
    } catch (e) {
      setEndError(e)
    } finally {
      setEnding(false)
    }
  }

  return (
    <AssistantRuntimeProvider runtime={runtime}>
      <FocusHeaderSync title={detail.title} uncounted={uncounted} />
      <div className="flex min-h-0 flex-1 flex-col">
        <header className="flex flex-wrap items-end justify-between gap-4 border-b px-4 pt-6 pb-4 md:px-8">
          <div className="flex min-w-0 flex-col gap-1">
            <div className="flex flex-wrap items-center gap-2">
              <h1 className="text-2xl leading-8 font-medium break-words">{detail.title}</h1>
              {detail.title_pending && <small>{t('admin.dimensions.translationPending')}</small>}
              <Badge variant={ended ? 'secondary' : 'default'}>{t(`chat.status.${status}`)}</Badge>
            </div>
            <div className="mt-1 flex flex-wrap items-center gap-2">
              <RoundCount uncounted={uncounted} />
              <StageIndicator stage={stage} />
            </div>
          </div>
          <div className="flex flex-wrap items-center gap-2">
            <Button variant="ghost" size="sm" asChild>
              <Link to={`/complaint?conversation=${encodeURIComponent(detail.id)}`}>{t('complaints.report')}</Link>
            </Button>
            <EndDiscussion
              ended={ended}
              suggestEnd={suggestEnd}
              pending={ending}
              error={endError}
              onClearError={() => setEndError(undefined)}
              onConfirm={endDiscussion}
            />
          </div>
        </header>

        <ChatThread
          opening={guidingQuestion ?? translate(isLang(detail.language) ? detail.language : DEFAULT_LANG, 'chat.thread.start')}
          showComposer={!ended}
          composerDisabled={ending}
          language={lang}
          onVoiceSource={(s: RecognitionSource) => messageSource.set(s)}
          realtime={realtime}
        />
        {ended ? (
          <div className="space-y-4 px-4 pb-6 md:px-8">
            <p className="type-note flex items-center gap-2 border border-ink-faint bg-paper px-3.5 py-2.5 text-ink">
              <Lock aria-hidden="true" className="size-4 shrink-0 text-ink-soft" strokeWidth={1.5} />
              <span>{t('chat.ended.readonly')}</span>
            </p>
            <SummaryPanel
              conversationId={detail.id}
              topicTitle={detail.title}
              turnCount={detail.turn_count}
              classroomName={detail.classroom_name}
              endedAt={detail.ended_at}
              pollMs={pollMs}
              maxPollMs={maxPollMs}
              onReadyChange={setSummaryReady}
            />
            {summaryReady ? <RecommendationsPanel conversationId={detail.id} pollMs={pollMs} maxPollMs={maxPollMs} /> : null}
            {summaryReady ? <RadarPanel conversationId={detail.id} pollMs={pollMs} maxPollMs={maxPollMs} /> : null}
            <ArgumentTreePanel conversationId={detail.id} topicTitle={detail.title} />
          </div>
        ) : null}
      </div>
    </AssistantRuntimeProvider>
  )
}

function FocusHeaderSync({ title, uncounted }: { title: string; uncounted: number }) {
  const t = useT()
  const count = Math.max(0, useAuiState((s) => s.thread.messages.filter((m) => m.role === 'user').length) - uncounted)
  useFocusHeader(title, t('shell.focus.rostraRound', { count }))
  return null
}

function RoundCount({ uncounted }: { uncounted: number }) {
  const t = useT()
  const count = useAuiState((s) => s.thread.messages.filter((m) => m.role === 'user').length) - uncounted
  return <span className="text-xs font-medium">{t('chat.round', { count })}</span>
}

type EndProps = {
  ended: boolean
  suggestEnd: boolean
  pending: boolean
  error: unknown
  onClearError: () => void
  onConfirm: () => Promise<void>
}

function EndDiscussion({ ended, suggestEnd, pending, error, onClearError, onConfirm }: EndProps) {
  const t = useT()
  const running = useAuiState((s) => s.thread.isRunning)
  const [open, setOpen] = useState(false)

  if (ended) return null

  const endButton = (
    <Button
      variant={suggestEnd ? 'default' : 'outline'}
      disabled={running || pending}
      onClick={() => {
        onClearError()
        setOpen(true)
      }}
    >
      {pending ? t('chat.end.ending') : t('chat.end.button')}
    </Button>
  )

  return (
    <>
      {suggestEnd ? (
        <Alert role="status" data-testid="suggest-end" className="w-full md:w-auto md:max-w-sm">
          <AlertTitle>{t('chat.suggestEnd.title')}</AlertTitle>
          <AlertDescription>
            <p>{t('chat.suggestEnd.body')}</p>
            <div className="mt-2">{endButton}</div>
          </AlertDescription>
        </Alert>
      ) : (
        endButton
      )}
      <ConfirmDialog
        open={open}
        onOpenChange={setOpen}
        title={t('chat.end.confirmTitle')}
        description={t('chat.end.confirmBody')}
        confirmLabel={t('chat.end.confirm')}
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
