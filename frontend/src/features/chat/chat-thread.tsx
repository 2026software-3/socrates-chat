import {
  ActionBarPrimitive,
  ComposerPrimitive,
  MessagePrimitive,
  ThreadPrimitive,
  useAui,
  useAuiState,
  type TextMessagePartComponent,
} from '@assistant-ui/react'
import { ArrowDown, ArrowUp, RefreshCw, Volume2, VolumeX } from 'lucide-react'
import { useCallback, useState, type KeyboardEvent, type ReactNode, type RefObject } from 'react'
import { Alert, AlertTitle } from '@/components/ui/alert'
import { Button } from '@/components/ui/button'
import { Alert as VeduteAlert } from '@/components/vedute/alert'
import { Button as VeduteButton } from '@/components/vedute/button'
import { DialogueBubble, DialogueInput } from '@/components/vedute/dialogue'
import { useMediaQuery } from '@/hooks/use-media-query'
import { useReplyPresentation } from './use-reply-presentation'
import { InRound, type MarkedRound } from './round-mark'
import { StudentMessage } from './message-edit'
import './dialogue.css'
import type { RealtimeHost } from '@/features/chat/voice/realtime/use-realtime-voice'
import { DemoReplies } from '@/features/chat/demo-replies'
import { VoiceControls, type ReplayControl } from '@/features/chat/voice/voice-controls'
import type { RecognitionSource } from '@/features/chat/voice/recognizer'
import { LengthNote } from '@/components/vedute/length-note'
import { errorText, useT } from '@/i18n'
import { LIMITS, overLimit } from '@/lib/limits'
import { ApiError } from '@/lib/api'


export function ChatThread({
  opening,
  initialLastId,
  showComposer,
  showUnanswered = true,
  composerDisabled,
  language,
  topicId,
  onVoiceSource,
  realtime,
  footer,
  viewport,
  onRealtimeLiveChange,
  round,
}: {
  /** 蘇格拉底的開場白：只顯示、不存成訊息，也不算回合（S-04.8） */
  opening: string
  /** 載入時已保存的最後一則訊息：直接顯示全文，不逐字重播也不重新報讀 */
  initialLastId: string | undefined
  showComposer: boolean
  showUnanswered?: boolean
  composerDisabled: boolean
  /** 這場對話的題目；示範模式的快速回覆只在示範題出現 */
  topicId: string | null
  /** 這場對話的語言；語音辨識與合成跟隨它（S-12.1） */
  language: string
  onVoiceSource: (source: RecognitionSource) => void
  realtime?: RealtimeHost
  footer?: ReactNode
  viewport: RefObject<HTMLDivElement | null>
  /** 即時語音開始與結束：頁首的隱私鎖頭據此多顯示語音那一段。 */
  onRealtimeLiveChange?: (live: boolean) => void
  /** 從邏輯樹跳回來時要標出的回合。 */
  round?: MarkedRound
}) {
  const t = useT()
  const latest = useAuiState((s) => s.thread.messages.at(-1))
  const threadRunning = useAuiState((s) => s.thread.isRunning)
  const reply = latest?.role === 'assistant' && latest.id !== initialLastId ? latest : undefined
  const rawText = reply?.content.map((part) => part.type === 'text' ? part.text : '').join('') ?? ''
  const failed = reply?.status?.type === 'incomplete'
  const presentation = useReplyPresentation(reply?.id, rawText, threadRunning, failed, typeof window.matchMedia === 'function')
  const busy = threadRunning || presentation.pending
  const [voiceActive, setVoiceActive] = useState(false)
  const [replay, setReplay] = useState<ReplayControl | undefined>(undefined)
  const offerReplay = useCallback((next: ReplayControl | undefined) => setReplay(next), [])
  const completed = reply?.status?.type === 'complete' && !busy
  const animateInk = useMediaQuery('(prefers-reduced-motion: no-preference)', false)
  const [readingEarlier, setReadingEarlier] = useState<{ id?: string; text: string } | null>(null)
  const unseenReply = Boolean(readingEarlier && rawText
    && (readingEarlier.id !== reply?.id || readingEarlier.text !== rawText))
  return (
    <ThreadPrimitive.Root className="dialogue-thread flex min-h-0 min-w-0 flex-1 flex-col gap-3 lg:gap-0 lg:border lg:border-ink-faint lg:bg-surface">
      <div className="dialogue-thread-history flex min-h-40 flex-1 flex-col border border-paper-deep bg-surface lg:border-0">
        <div className="flex min-h-11 shrink-0 items-center px-3.5 lg:sr-only">
          <h2 className="type-h3 text-ink">{t('chat.thread.heading')}</h2>
        </div>
      <ThreadPrimitive.Viewport
        ref={viewport}
        // 停在標出的回合，之後版面改變也不捲到底
        autoScroll={round ? false : undefined}
        scrollToBottomOnRunStart={!showComposer}
        scrollToBottomOnInitialize={showComposer}
        onScroll={(event) => {
          const element = event.currentTarget
          const atBottom = element.scrollHeight - element.scrollTop - element.clientHeight <= 2
          setReadingEarlier((position) => atBottom ? null : position ?? { id: reply?.id, text: rawText })
        }}
        role="log"
        tabIndex={0}
        aria-live="off"
        aria-label={t('chat.thread.label')}
        className={showComposer
          ? 'dialogue-scroll flex min-h-0 flex-1 flex-col overflow-y-auto px-3.5 pb-3 lg:px-6 lg:py-5'
          : 'dialogue-scroll flex min-h-0 flex-1 flex-col overflow-y-auto px-3.5 py-3 lg:px-6 lg:py-5'}
      >
        <div className="dialogue-thread-messages flex flex-col gap-4">
          <div data-testid="opening" className="flex flex-col items-start">
            <DialogueBubble speaker="socrates" label={t('chat.thread.ai')} guide="opening">
              <p className="whitespace-pre-wrap">{opening}</p>
            </DialogueBubble>
          </div>
          <ThreadPrimitive.Messages>{() => <ChatMessage round={round} active={showComposer} replyId={reply?.id} replay={showComposer ? replay : undefined} replayLocked={busy}
            editLocked={busy || voiceActive || composerDisabled || replay?.playing !== undefined} presentation={presentation} animateInk={animateInk} showUnanswered={showUnanswered} />}</ThreadPrimitive.Messages>
        </div>
      </ThreadPrimitive.Viewport>
      </div>
      <p role="status" aria-atomic="true" className="sr-only">{completed && rawText ? `${t('chat.thread.ai')}: ${rawText}` : ''}</p>
      {showComposer ? (
        <div data-testid="composer-area" className="relative flex flex-col gap-2 border-t border-paper-deep px-2 pt-2 pb-1 lg:mx-6 lg:border-ink-faint lg:px-3 lg:pb-14">
          {unseenReply && <VeduteButton variant="quiet" className="absolute end-3 top-0 -translate-y-full" onClick={() => {
            const element = viewport.current
            if (!element) return
            element.scrollTop = element.scrollHeight
            element.focus({ preventScroll: true })
            setReadingEarlier(null)
          }}><ArrowDown aria-hidden />{t('chat.design.newReply')}</VeduteButton>}
          <PendingReply />
          <DemoReplies topicId={topicId} disabled={composerDisabled} />
          <ChatComposer disabled={composerDisabled} running={busy} language={language} onVoiceSource={onVoiceSource} realtime={realtime}
            onConverseChange={setVoiceActive} onLiveChange={onRealtimeLiveChange} onReplayChange={offerReplay} />
        </div>
      ) : footer}
    </ThreadPrimitive.Root>
  )
}

const PlainText: TextMessagePartComponent = ({ text }) => <p className="break-words whitespace-pre-wrap">{text}</p>

type ReplyPresentation = ReturnType<typeof useReplyPresentation>

function ChatMessage({ round, active, replyId, replay, replayLocked, editLocked, presentation, animateInk, showUnanswered }: {
  round?: MarkedRound; active: boolean; replyId?: string; replay?: ReplayControl; replayLocked: boolean; editLocked: boolean; presentation: ReplyPresentation; animateInk: boolean; showUnanswered: boolean
}) {
  const role = useAuiState((s) => s.message.role)
  const id = useAuiState((s) => s.message.id)
  return <InRound round={round} id={id}>{role === 'user' ? <StudentMessage locked={editLocked} /> : (
    <AiMessage id={id} active={active} replay={replay} replayLocked={replayLocked} presentation={id === replyId ? presentation : undefined} animateInk={animateInk} showUnanswered={showUnanswered} />
  )}</InRound>
}

function useStatusErrorText(): string | undefined {
  const t = useT()
  const code = useAuiState((s) => {
    const st = s.message.status
    return st?.type === 'incomplete' && st.reason === 'error' ? String(st.error ?? 'internal') : undefined
  })
  return code === undefined ? undefined : errorText(t, new ApiError(0, code, ''))
}

function AiMessage({ id, active, replay, replayLocked, presentation, animateInk, showUnanswered }: {
  id: string; active: boolean; replay?: ReplayControl; replayLocked: boolean; presentation?: ReplyPresentation; animateInk: boolean; showUnanswered: boolean
}) {
  const t = useT()
  const status = useAuiState((s) => s.message.status?.type)
  const last = useAuiState((s) => s.thread.messages.at(-1)?.id === s.message.id)
  const storedText = useAuiState((s) => s.message.content.some((p) => p.type === 'text' && p.text.length > 0))
  const fullText = useAuiState((s) => s.message.content.map((p) => p.type === 'text' ? p.text : '').join(''))
  const running = status === 'running' || Boolean(presentation?.pending)
  const hasText = presentation ? Boolean(presentation.text) : storedText
  const failure = useStatusErrorText()
  const current = (active || showUnanswered) && last && status === 'complete' && !running && hasText

  if (!hasText && !running && failure === undefined) return null

  return (
    <MessagePrimitive.Root
      data-role="ai"
      aria-live="off"
      aria-busy={running || undefined}
      className="flex flex-col items-start gap-1"
    >
      {/* 重播比照學生訊息的編輯鈕放在氣泡側邊，一直顯示，切換語音模式時版面不位移（2026-12-20） */}
      <div className="flex w-full items-center gap-1">
        {hasText || (active && running) ? (
          <DialogueBubble speaker="socrates" label={t('chat.thread.ai')} currentLabel={current
            ? t(active ? 'chat.design.awaitingAnswer' : 'chat.end.unanswered') : undefined}>
            {hasText ? (
              presentation ? <StreamingText presentation={presentation} running={running} animateInk={animateInk} />
                : <MessagePrimitive.Parts components={{ Text: PlainText }} />
            ) : <p className="dialogue-thinking type-body w-fit">{t('chat.thread.thinking')}</p>}
          </DialogueBubble>
        ) : null}
        {replay && hasText && !running && status === 'complete' ? (
          replay.playing === id ? (
            // 正在重播這則：同一個位置換成停止鈕，文字模式也停得掉（#1025）
            <VeduteButton variant="icon" className="vedute-dialogue-edit mt-6 shrink-0" aria-label={t('voice.stopSpeaking')} onClick={replay.stop}>
              <VolumeX aria-hidden />
            </VeduteButton>
          ) : (
            // 有回覆在串流、或語音對話正在進行時停用，舊訊息的重播不會打斷新回覆
            <VeduteButton variant="icon" className="vedute-dialogue-edit mt-6 shrink-0" aria-label={t('voice.replay')}
              disabled={replayLocked || replay.locked} onClick={() => replay.play(id, fullText)}>
              <Volume2 aria-hidden />
            </VeduteButton>
          )
        ) : null}
      </div>
      {active && failure !== undefined ? (
        <VeduteAlert kind="error" className="w-fit max-w-full" aria-live="assertive">
          <p className="type-body-strong">{hasText ? t('chat.thread.interrupted') : failure}</p>
          {hasText ? <p className="type-note">{failure}</p> : null}
          <ActionBarPrimitive.Root className="mt-2">
            <ActionBarPrimitive.Reload asChild>
              <VeduteButton variant="link">
                <RefreshCw aria-hidden />
                {t('chat.thread.retry')}
              </VeduteButton>
            </ActionBarPrimitive.Reload>
          </ActionBarPrimitive.Root>
        </VeduteAlert>
      ) : null}
    </MessagePrimitive.Root>
  )
}

function StreamingText({ presentation, running, animateInk }: {
  presentation: ReplyPresentation; running: boolean; animateInk: boolean
}) {
  const { letters, batches, text } = presentation
  const fades = animateInk ? batches : []
  const first = fades[0]
  return <p className="whitespace-pre-wrap">{first ? letters.slice(0, first.start).join('') : text}{fades.map((batch) => (
    <span key={batch.start} className="dialogue-ink-in">{letters.slice(batch.start, batch.end).join('')}</span>
  ))}{running && <span aria-hidden="true" className="dialogue-caret" />}</p>
}

function PendingReply() {
  const t = useT()
  const aui = useAui()
  const lastUserId = useAuiState((s) => {
    const last = s.thread.messages.at(-1)
    return last?.role === 'user' && !s.thread.isRunning ? last.id : undefined
  })
  if (lastUserId === undefined) return null
  return (
    <Alert role="status">
      <AlertTitle>{t('chat.pending.title')}</AlertTitle>
      <Button type="button" variant="outline" size="sm" className="mt-2" onClick={() => aui.thread().startRun({ parentId: lastUserId })}>
        <RefreshCw aria-hidden />
        {t('chat.thread.retry')}
      </Button>
    </Alert>
  )
}

function ChatComposer({
  disabled: externalDisabled,
  running,
  language,
  onVoiceSource,
  realtime,
  onConverseChange,
  onLiveChange,
  onReplayChange,
}: {
  disabled: boolean
  running: boolean
  language: string
  onVoiceSource: (source: RecognitionSource) => void
  realtime?: RealtimeHost
  onConverseChange: (active: boolean) => void
  onLiveChange?: (live: boolean) => void
  onReplayChange: (replay: ReplayControl | undefined) => void
}) {
  const t = useT()
  const lastFailed = useAuiState((s) => {
    const last = s.thread.messages.at(-1)
    return last?.role === 'assistant' && last.status?.type === 'incomplete' && last.status.reason === 'error'
  })
  const disabled = externalDisabled || lastFailed
  const draft = useAuiState((s) => s.composer.text)
  const tooLong = overLimit(draft, LIMITS.message)
  const sendLocked = disabled || running || tooLong
  const inputProps = {
    'aria-label': t('chat.thread.inputLabel'),
    placeholder: t(running ? 'chat.design.replyPlaceholder' : 'chat.thread.placeholder'),
    // 過長時 Enter 也不送出；內容保留給學生縮短
    submitMode: tooLong ? 'none' as const : undefined, 'aria-invalid': tooLong || undefined, rows: 1, disabled,
    // 回覆中可以先打下一則；Esc 不能因此中斷回覆
    cancelOnEscape: false,
    onKeyDown: (event: KeyboardEvent<HTMLTextAreaElement>) => {
      // 回覆中按 Enter 不送出也不換行；Shift+Enter 與輸入法選字照常
      const composing = event.nativeEvent.isComposing || event.keyCode === 229
      if (running && event.key === 'Enter' && !event.shiftKey && !composing) event.preventDefault()
    },
  }
  return (
    <ComposerPrimitive.Root data-guide="composer" className="flex flex-col gap-2">
      {lastFailed ? (
        <p role="status" className="text-muted-foreground w-full text-sm">
          {t('chat.thread.retryFirst')}
        </p>
      ) : null}
      <LengthNote value={draft} limit={LIMITS.message} />
      <VoiceControls
        language={language}
        onSource={onVoiceSource}
        disabled={disabled}
        realtime={realtime}
        onConverseChange={onConverseChange}
        onLiveChange={onLiveChange}
        onReplayChange={onReplayChange}
        textComposer={{
          input: <DialogueInput><ComposerPrimitive.Input {...inputProps} /></DialogueInput>,
          sendButton: <ComposerPrimitive.Send asChild>
            <VeduteButton variant="icon" type="submit" className="vedute-dialogue-send" aria-label={t('chat.thread.send')} data-locked={sendLocked ? '' : undefined}
              {...(sendLocked ? { disabled: true } : {})}><ArrowUp aria-hidden /></VeduteButton>
          </ComposerPrimitive.Send>,
        }}
      />
    </ComposerPrimitive.Root>
  )
}
