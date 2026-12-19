import { useAui, useAuiState } from '@assistant-ui/react'
import { Mic, RotateCcw, Send, Square, Volume2 } from 'lucide-react'
import { useEffect, useMemo, useState, type ReactNode } from 'react'
import { Alert, AlertDescription } from '@/components/ui/alert'
import { Button } from '@/components/ui/button'
import { Button as VeduteButton } from '@/components/vedute/button'
import { Label } from '@/components/ui/label'
import { Switch } from '@/components/ui/switch'
import type { BargeInStatus } from '@/features/chat/voice/audio/barge-in'
import { PROCESSING_FEATURES, type FeatureStatus, type ProcessingFeature } from '@/features/chat/voice/audio/microphone'
import type { RealtimePhase } from '@/features/chat/voice/realtime/realtime-session'
import { useRealtimeVoice, type RealtimeHost, type RealtimeNotice } from '@/features/chat/voice/realtime/use-realtime-voice'
import type { RecognitionSource } from '@/features/chat/voice/recognizer'
import { useVoice, type VoiceHost, type VoiceNotice, type VoicePhase, type VoiceReply } from '@/features/chat/voice/use-voice'
import { useT, type MessageKey } from '@/i18n'

const PHASE_STATUS: Record<Exclude<VoicePhase, 'idle'>, MessageKey> = {
  countdown: 'voice.status.countdown',
  listening: 'voice.status.listening',
  review: 'voice.status.review',
  transcribing: 'voice.status.transcribing',
  waiting: 'voice.status.waiting',
  speaking: 'voice.status.speaking',
}

const REALTIME_STATUS: Record<RealtimePhase, MessageKey> = {
  connecting: 'voice.status.connecting',
  listening: 'voice.status.listening',
  transcribing: 'voice.status.transcribing',
  waiting: 'voice.status.waiting',
  speaking: 'voice.status.speaking',
}

function useLatestReply(): VoiceReply | undefined {
  const reply = useAuiState((s) => {
    const last = s.thread.messages.at(-1)
    if (last?.role !== 'assistant') return undefined
    const text = last.content.flatMap((p) => (p.type === 'text' ? [p.text] : [])).join('')
    const status: VoiceReply['status'] = s.thread.isRunning
      ? 'running'
      : last.status?.type === 'incomplete'
        ? 'failed'
        : 'complete'
    return JSON.stringify({ id: last.id, text, status } satisfies VoiceReply)
  })
  return useMemo(() => (reply ? (JSON.parse(reply) as VoiceReply) : undefined), [reply])
}

const FEATURE_LABEL: Record<ProcessingFeature, string> = {
  echoCancellation: 'AEC',
  noiseSuppression: 'NS',
  autoGainControl: 'AGC',
}

const FEATURE_STATUS: Record<FeatureStatus, MessageKey> = {
  active: 'voice.audio.active',
  inactive: 'voice.audio.inactive',
  unreported: 'voice.audio.unreported',
  unsupported: 'voice.audio.unsupported',
}

const MONITOR_STATE: Record<BargeInStatus['state'], MessageKey> = {
  idle: 'voice.audio.state.idle',
  starting: 'voice.audio.state.starting',
  monitoring: 'voice.audio.state.monitoring',
  failed: 'voice.audio.state.failed',
}

type ShownNotice = VoiceNotice | RealtimeNotice | 'realtimeFallback'

const INFO_NOTICES: ShownNotice[] = ['hint', 'bargeIn', 'queuedSend', 'realtimeFallback', 'noSpeech', 'recognitionFailed', 'reconnected']

function AudioDiagnostics({ status }: { status: BargeInStatus }) {
  const t = useT()
  const { microphone, echoRisk, failure } = status
  return (
    <details className="text-muted-foreground px-2 text-xs" data-testid="voice-audio-diagnostics">
      <summary className="cursor-pointer">{t('voice.audio.title')}</summary>
      <ul className="mt-1 space-y-0.5">
        <li>
          {t('voice.audio.monitor')}: {t(MONITOR_STATE[status.state])}
          {failure ? ` (${failure})` : ''}
        </li>
        {microphone
          ? PROCESSING_FEATURES.map((f) => (
              <li key={f}>
                {FEATURE_LABEL[f]}: {t(FEATURE_STATUS[microphone.features[f].status])}
              </li>
            ))
          : null}
        {echoRisk === 'high' ? <li>{t('voice.audio.echoHigh')}</li> : null}
      </ul>
    </details>
  )
}

export function VoiceControls({
  language,
  onSource,
  disabled,
  realtime,
  input,
  sendButton,
  textComposer,
  onConverseChange,
}: {
  language: string
  onSource: (source: RecognitionSource) => void
  disabled?: boolean
  realtime?: RealtimeHost
  input: ReactNode
  sendButton: ReactNode
  textComposer?: { input: ReactNode; sendButton: ReactNode }
  /** 語音對話（輪流或即時）開始與結束：對話頁據此停用訊息編輯（S-02.5）。 */
  onConverseChange?: (active: boolean) => void
}) {
  const t = useT()
  const aui = useAui()
  const reply = useLatestReply()
  const replyPending = useAuiState((s) => {
    const last = s.thread.messages.at(-1)
    return s.thread.isRunning || last?.role === 'user' || last?.status?.type === 'incomplete'
  })

  const host: VoiceHost = {
    language,
    getText: () => aui.composer().getState().text,
    setText: (text) => aui.composer().setText(text),
    send: () => aui.composer().send(),
    onSource,
  }
  const v = useVoice(host, reply)
  const [fellBack, setFellBack] = useState(false)
  const rt = useRealtimeVoice(realtime, true, () => {
    setFellBack(true)
    v.toggleConverse()
  })
  const live = rt.active

  const converse = v.mode === 'converse' || live
  useEffect(() => {
    onConverseChange?.(converse)
  }, [converse, onConverseChange])
  const listening = v.phase === 'listening' || v.phase === 'countdown' || v.phase === 'review'
  const dictating = v.mode === 'dictate' && v.phase === 'listening'
  const textMode = textComposer && !converse && v.mode !== 'dictate'

  const status = live
    ? t(REALTIME_STATUS[rt.phase])
    : v.phase !== 'idle'
      ? t(PHASE_STATUS[v.phase])
      : converse
        ? t('voice.status.paused')
        : ''
  const speaking = live ? rt.phase === 'speaking' || rt.phase === 'waiting' : v.phase === 'speaking'
  const notice: ShownNotice | undefined = rt.notice ?? (fellBack ? 'realtimeFallback' : v.notice)

  function toggleConversation() {
    if (live) rt.stop()
    else if (v.mode !== 'converse' && rt.available) rt.start()
    else v.toggleConverse()
  }

  function dismissNotice() {
    if (rt.notice) rt.dismissNotice()
    else if (fellBack) setFellBack(false)
    else v.dismissNotice()
  }

  return (
    <div
      className="w-full min-w-0 space-y-2"
      data-testid="voice-controls"
      onInputCapture={(event) => {
        const target = event.target
        if (target instanceof HTMLTextAreaElement || target instanceof HTMLInputElement) {
          v.stopDictationForEdit()
        }
      }}
    >
      {/* 膠囊輸入列：輸入框在左，語音（即時對話、語音輸入）與送出在右 */}
      {textMode ? (
        <div className="flex items-end gap-1.5 md:gap-3">
          {textComposer.input}
          <VeduteButton variant="icon" aria-label={t('voice.converse.start')} onClick={toggleConversation}
            disabled={disabled || (rt.available && replyPending)}>
            <Volume2 aria-hidden />
          </VeduteButton>
          <VeduteButton variant="icon" className="vedute-dialogue-mic" aria-label={t('voice.dictate.start')}
            disabled={disabled} onClick={v.toggleDictate}>
            <Mic aria-hidden />
          </VeduteButton>
          {textComposer.sendButton}
        </div>
      ) : <div className="bg-paper focus-within:ring-ring/50 flex items-end gap-1 rounded-3xl border py-1.5 pr-1.5 pl-5 focus-within:ring-2">
        <fieldset disabled={live} className="contents">
          {input}
        </fieldset>
        <Button
          type="button"
          size="lg"
          variant={converse ? 'default' : 'ghost'}
          className="shrink-0 rounded-full px-3"
          aria-label={converse ? t('voice.converse.stop') : t('voice.converse.start')}
          aria-pressed={converse}
          disabled={disabled || (rt.available && !live && replyPending)}
          onClick={toggleConversation}
        >
          <Volume2 aria-hidden />
          <span className="text-sm">{converse ? t('voice.converse.shortStop') : t('voice.converse.short')}</span>
        </Button>
        <Button
          type="button"
          size="icon-lg"
          variant={dictating ? 'default' : 'ghost'}
          className="shrink-0 rounded-full"
          aria-label={dictating ? t('voice.dictate.stop') : converse ? t('voice.speak') : t('voice.dictate.start')}
          aria-pressed={dictating}
          disabled={disabled || (live && !speaking)}
          onClick={live ? rt.interrupt : v.toggleDictate}
        >
          {dictating ? <Square aria-hidden /> : <Mic aria-hidden />}
        </Button>
        <fieldset disabled={live} className="contents">
          {sendButton}
        </fieldset>
      </div>}
      {live ? <p className="text-muted-foreground px-2 text-xs">{t('voice.realtime.privacy')}</p> : null}
      {converse ? (
        <div className="flex flex-wrap items-center gap-x-4 gap-y-2 px-2">
          {live ? null : (
            <div className="flex items-center gap-2">
              <Switch id="voice-auto-send" checked={v.autoSend} onCheckedChange={v.setAutoSend} />
              <Label htmlFor="voice-auto-send" className="text-xs sm:text-sm">
                {t('voice.autoSend')}
              </Label>
            </div>
          )}
        </div>
      ) : null}
      {live ? (
        <AudioDiagnostics status={{ state: rt.phase === 'connecting' ? 'starting' : 'monitoring', microphone: rt.microphone }} />
      ) : converse ? (
        <AudioDiagnostics status={v.audioStatus} />
      ) : null}

      {status ? (
        <p role="status" aria-live="polite" className="text-muted-foreground text-sm">
          {status}
        </p>
      ) : null}

      {v.phase === 'countdown' ? (
        <div
          role="progressbar"
          aria-label={t('voice.status.countdown')}
          aria-valuemin={0}
          aria-valuemax={100}
          aria-valuenow={Math.round(v.countdown * 100)}
          className="bg-muted h-1.5 w-full overflow-hidden rounded-full"
        >
          <div className="bg-primary h-full transition-[width] duration-100" style={{ width: `${v.countdown * 100}%` }} />
        </div>
      ) : null}

      {converse && !live && listening ? (
        <div className="flex flex-wrap gap-2">
          <Button type="button" size="sm" onClick={v.sendNow}>
            <Send aria-hidden />
            {t('voice.sendNow')}
          </Button>
          {v.phase === 'countdown' || v.phase === 'review' ? (
            <Button type="button" size="sm" variant="outline" onClick={v.keepListening}>
              {t('voice.notDone')}
            </Button>
          ) : null}
        </div>
      ) : null}

      {converse && speaking ? (
        <div className="flex flex-wrap gap-2">
          <Button type="button" size="sm" variant="outline" onClick={live ? rt.interrupt : v.stopSpeaking}>
            <Square aria-hidden />
            {t('voice.stopSpeaking')}
          </Button>
        </div>
      ) : null}
      {converse && !live && reply?.status === 'complete' && reply.text && (v.phase === 'idle' || listening) ? (
        <Button type="button" size="sm" variant="ghost" onClick={v.replay}>
          <RotateCcw aria-hidden />
          {t('voice.replay')}
        </Button>
      ) : null}

      {notice ? (
        <Alert role="status" variant={INFO_NOTICES.includes(notice) ? 'default' : 'destructive'}>
          <AlertDescription className="flex flex-wrap items-center justify-between gap-2">
            <span>{t(`voice.notice.${notice}`)}</span>
            <Button type="button" size="sm" variant="ghost" onClick={dismissNotice}>
              {t('voice.dismiss')}
            </Button>
          </AlertDescription>
        </Alert>
      ) : null}
    </div>
  )
}
