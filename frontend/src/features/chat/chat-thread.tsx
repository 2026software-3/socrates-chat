import {
  ActionBarPrimitive,
  AuiIf,
  ComposerPrimitive,
  MessagePrimitive,
  ThreadPrimitive,
  useAui,
  useAuiState,
  type TextMessagePartComponent,
} from '@assistant-ui/react'
import { ArrowDown, ArrowUp, RefreshCw, Send } from 'lucide-react'
import { useState, type ReactNode, type RefObject } from 'react'
import { Alert, AlertTitle } from '@/components/ui/alert'
import { Button } from '@/components/ui/button'
import { Alert as VeduteAlert } from '@/components/vedute/alert'
import { Button as VeduteButton } from '@/components/vedute/button'
import { DialogueBubble, DialogueInput } from '@/components/vedute/dialogue'
import { useMediaQuery } from '@/hooks/use-media-query'
import { useReplyPresentation } from './use-reply-presentation'
import './dialogue.css'
import type { RealtimeHost } from '@/features/chat/voice/realtime/use-realtime-voice'
import { VoiceControls } from '@/features/chat/voice/voice-controls'
import type { RecognitionSource } from '@/features/chat/voice/recognizer'
import { errorText, useT } from '@/i18n'
import { ApiError } from '@/lib/api'

/** 後端單則訊息長度上限（invalid_message）。 */
const MAX_LENGTH = 4000


/**
 * 對話串。只用 assistant-ui 的 primitives（狀態、串流與重試由 runtime 處理），外觀與文字自己渲染：
 * 不顯示附件、推理、工具、編輯、分支與其他與後端契約無關的功能，也只顯示 AI 回覆文字本身。
 */
export function ChatThread({
  showComposer,
  showUnanswered = true,
  composerDisabled,
  language,
  onVoiceSource,
  realtime,
  footer,
  toolbar,
  viewport,
}: {
  showComposer: boolean
  showUnanswered?: boolean
  composerDisabled: boolean
  /** 這場對話的語言；語音辨識與合成跟隨它（S-12.1） */
  language: string
  /** 輸入框目前的文字是以哪種語音來源輸入的；送出時一起保存（S-05.4） */
  onVoiceSource: (source: RecognitionSource) => void
  /** 伺服器端語音對話；這場對話不能用時不提供 */
  realtime?: RealtimeHost
  footer?: ReactNode
  toolbar?: ReactNode
  viewport: RefObject<HTMLDivElement | null>
}) {
  const t = useT()
  const aui = useAui()
  const [initialLastId] = useState(() => aui.thread().getState().messages.at(-1)?.id)
  const latest = useAuiState((s) => s.thread.messages.at(-1))
  const threadRunning = useAuiState((s) => s.thread.isRunning)
  const reply = latest?.role === 'assistant' && latest.id !== initialLastId ? latest : undefined
  const rawText = reply?.content.map((part) => part.type === 'text' ? part.text : '').join('') ?? ''
  const failed = reply?.status?.type === 'incomplete'
  const presentation = useReplyPresentation(reply?.id, rawText, threadRunning, failed, typeof window.matchMedia === 'function')
  const busy = threadRunning || presentation.pending
  const completed = reply?.status?.type === 'complete' && !busy
  const animateInk = useMediaQuery('(prefers-reduced-motion: no-preference)', false)
  const [readingEarlier, setReadingEarlier] = useState<{ id?: string; text: string } | null>(null)
  const unseenReply = Boolean(readingEarlier && rawText
    && (readingEarlier.id !== reply?.id || readingEarlier.text !== rawText))
  return (
    <ThreadPrimitive.Root className="dialogue-thread flex min-h-0 min-w-0 flex-1 flex-col gap-3 lg:gap-0 lg:border lg:border-ink-faint lg:bg-surface">
      <div className="dialogue-thread-history flex min-h-40 flex-1 flex-col border border-paper-deep bg-surface lg:border-0">
        <div className="flex shrink-0 items-center justify-between gap-2 px-3.5 lg:sr-only">
          <h2 className="type-h3 text-ink">{t('chat.thread.heading')}</h2>
          <div className="flex items-center lg:hidden">
            {toolbar}
          </div>
        </div>
      <ThreadPrimitive.Viewport
        ref={viewport}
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
        <AuiIf condition={(s) => s.thread.messages.length === 0}>
          <p className="type-body m-auto max-w-prose py-8 text-center text-ink-soft">{t('chat.thread.start')}</p>
        </AuiIf>
        <div className="dialogue-thread-messages flex flex-col gap-2">
          <ThreadPrimitive.Messages>{() => <ChatMessage active={showComposer} replyId={reply?.id}
            presentation={presentation} animateInk={animateInk} showUnanswered={showUnanswered} />}</ThreadPrimitive.Messages>
        </div>
      </ThreadPrimitive.Viewport>
      </div>
      <p role="status" aria-atomic="true" className="sr-only">{completed && rawText ? `${t('chat.thread.ai')}: ${rawText}` : ''}</p>
      {showComposer ? (
        <div className="relative flex flex-col gap-2 border-t border-paper-deep px-2 pt-2 pb-1 lg:mx-6 lg:border-ink-faint lg:px-3 lg:pb-14">
          {unseenReply && <VeduteButton variant="quiet" className="absolute end-3 top-0 -translate-y-full" onClick={() => {
            const element = viewport.current
            if (!element) return
            element.scrollTop = element.scrollHeight
            element.focus({ preventScroll: true })
            setReadingEarlier(null)
          }}><ArrowDown aria-hidden />{t('chat.design.newReply')}</VeduteButton>}
          <PendingReply />
          <ChatComposer disabled={composerDisabled} running={busy} language={language} onVoiceSource={onVoiceSource} realtime={realtime} />
          <div className="flex flex-wrap items-baseline justify-between gap-x-3">
            <p className="type-note text-ink-soft">{t('chat.privacy')}</p>
            {footer}
          </div>
        </div>
      ) : footer}
    </ThreadPrimitive.Root>
  )
}

const PlainText: TextMessagePartComponent = ({ text }) => <p className="break-words whitespace-pre-wrap">{text}</p>

type ReplyPresentation = ReturnType<typeof useReplyPresentation>

function ChatMessage({ active, replyId, presentation, animateInk, showUnanswered }: {
  active: boolean; replyId?: string; presentation: ReplyPresentation; animateInk: boolean; showUnanswered: boolean
}) {
  const role = useAuiState((s) => s.message.role)
  const id = useAuiState((s) => s.message.id)
  return role === 'user' ? <StudentMessage /> : (
    <AiMessage active={active} presentation={id === replyId ? presentation : undefined} animateInk={animateInk} showUnanswered={showUnanswered} />
  )
}

function StudentMessage() {
  const t = useT()
  return (
    <MessagePrimitive.Root data-role="student" className="flex flex-col">
      <DialogueBubble speaker="student" label={t('chat.thread.you')}>
        <MessagePrimitive.Parts components={{ Text: PlainText }} />
      </DialogueBubble>
    </MessagePrimitive.Root>
  )
}

/** 失敗訊息的錯誤碼 → 翻譯文字（錯誤碼由 adapter 放在 status.error）。 */
function useStatusErrorText(): string | undefined {
  const t = useT()
  const code = useAuiState((s) => {
    const st = s.message.status
    return st?.type === 'incomplete' && st.reason === 'error' ? String(st.error ?? 'internal') : undefined
  })
  return code === undefined ? undefined : errorText(t, new ApiError(0, code, ''))
}

function AiMessage({ active, presentation, animateInk, showUnanswered }: {
  active: boolean; presentation?: ReplyPresentation; animateInk: boolean; showUnanswered: boolean
}) {
  const t = useT()
  const status = useAuiState((s) => s.message.status?.type)
  const last = useAuiState((s) => s.thread.messages.at(-1)?.id === s.message.id)
  const storedText = useAuiState((s) => s.message.content.some((p) => p.type === 'text' && p.text.length > 0))
  const running = status === 'running' || Boolean(presentation?.pending)
  const hasText = presentation ? Boolean(presentation.text) : storedText
  const failure = useStatusErrorText()
  const current = (active || showUnanswered) && last && status === 'complete' && !running && hasText

  // 達回合上限而自動結束時沒有 AI 回覆：不顯示空泡泡
  if (!hasText && !running && failure === undefined) return null

  return (
    <MessagePrimitive.Root
      data-role="ai"
      aria-live="off"
      aria-busy={running || undefined}
      className="flex flex-col items-start gap-1"
    >
      {hasText || (active && running) ? (
        <DialogueBubble speaker="socrates" label={t('chat.thread.ai')} currentLabel={current
          ? t(active ? 'chat.design.awaitingAnswer' : 'chat.end.unanswered') : undefined}>
          {hasText ? (
            presentation ? <StreamingText presentation={presentation} running={running} animateInk={animateInk} />
              : <MessagePrimitive.Parts components={{ Text: PlainText }} />
          ) : <p className="dialogue-thinking type-body w-fit">{t('chat.thread.thinking')}</p>}
        </DialogueBubble>
      ) : null}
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

/** 載入歷史時最後一則是學生訊息、AI 還沒回覆（例如上次串流失敗後重新整理）：只重開串流。 */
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
      <Button variant="outline" size="sm" className="mt-2" onClick={() => aui.thread().startRun({ parentId: lastUserId })}>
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
}: {
  disabled: boolean
  running: boolean
  language: string
  onVoiceSource: (source: RecognitionSource) => void
  realtime?: RealtimeHost
}) {
  const t = useT()
  // 最後一則 AI 回覆失敗時鎖住輸入：先按重試，避免在未保存／未回覆的訊息後再疊新訊息
  const lastFailed = useAuiState((s) => {
    const last = s.thread.messages.at(-1)
    return last?.role === 'assistant' && last.status?.type === 'incomplete' && last.status.reason === 'error'
  })
  const disabled = externalDisabled || lastFailed
  const inputProps = {
    'aria-label': t('chat.thread.inputLabel'),
    placeholder: t(running ? 'chat.design.replyPlaceholder' : 'chat.thread.placeholder'),
    maxLength: MAX_LENGTH, rows: 1, disabled: disabled || running,
  }
  return (
    <ComposerPrimitive.Root className="flex flex-col gap-2">
      {lastFailed ? (
        <p role="status" className="text-muted-foreground w-full text-sm">
          {t('chat.thread.retryFirst')}
        </p>
      ) : null}
      <VoiceControls
        language={language}
        onSource={onVoiceSource}
        disabled={disabled}
        realtime={realtime}
        textComposer={{
          input: <DialogueInput><ComposerPrimitive.Input {...inputProps} /></DialogueInput>,
          sendButton: <ComposerPrimitive.Send asChild>
            <VeduteButton variant="icon" type="submit" className="vedute-dialogue-send" aria-label={t('chat.thread.send')} data-locked={disabled || running ? '' : undefined}
              {...(disabled || running ? { disabled: true } : {})}><Send aria-hidden /></VeduteButton>
          </ComposerPrimitive.Send>,
        }}
        input={
          <ComposerPrimitive.Input
            {...inputProps}
            className="max-h-40 min-h-10 min-w-0 flex-1 resize-none self-center bg-transparent py-1.5 text-base outline-none disabled:opacity-50 md:text-sm"
          />
        }
        sendButton={
          <ComposerPrimitive.Send asChild>
            {/* 不能直接傳 disabled={false}：會蓋掉 Send 自己依「輸入為空／AI 回覆中」算出的停用狀態 */}
            <Button
              type="submit"
              size="icon-lg"
              className="shrink-0 rounded-full"
              aria-label={t('chat.thread.send')}
              {...(disabled ? { disabled: true } : {})}
            >
              <ArrowUp aria-hidden />
            </Button>
          </ComposerPrimitive.Send>
        }
      />
    </ComposerPrimitive.Root>
  )
}
