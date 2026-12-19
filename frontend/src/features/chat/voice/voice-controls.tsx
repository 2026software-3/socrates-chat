import { useAui, useAuiState } from '@assistant-ui/react'
import {
  AudioLines, AudioWaveform, Check, ChevronLeft, ChevronRight, CircleAlert, CircleCheck, CircleDashed, CircleHelp, CircleMinus, CircleSlash, Ear, Ellipsis,
  CircleDotDashed, Mic, Repeat, Send, Settings, SlidersHorizontal, Square, Timer, TriangleAlert, Volume2, VolumeX, type LucideIcon,
} from 'lucide-react'
import { useCallback, useEffect, useMemo, useRef, useState, type ReactNode } from 'react'
import { Alert, AlertDescription } from '@/components/ui/alert'
import { Button } from '@/components/ui/button'
import { Button as VeduteButton } from '@/components/vedute/button'
import { IconPopover } from '@/components/vedute/popover'
import { Toast, type ToastNotification } from '@/components/vedute/toast'
import { InfoHint } from '@/components/vedute/info-hint'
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

type StatusIcon = { icon: LucideIcon; tone: string }

const MONITOR_ICON: Record<BargeInStatus['state'], StatusIcon> = {
  idle: { icon: CircleDashed, tone: 'text-ink-soft' },
  starting: { icon: CircleDotDashed, tone: 'text-ink-soft' },
  monitoring: { icon: CircleCheck, tone: 'text-aerugo' },
  failed: { icon: CircleAlert, tone: 'text-error' },
}

const FEATURE_STATUS_ICON: Record<FeatureStatus, StatusIcon> = {
  active: { icon: CircleCheck, tone: 'text-aerugo' },
  inactive: { icon: CircleMinus, tone: 'text-ink-soft' },
  unreported: { icon: CircleHelp, tone: 'text-ink-soft' },
  unsupported: { icon: CircleSlash, tone: 'text-ink-soft' },
}

const FEATURE_ICON: Record<ProcessingFeature, LucideIcon> = {
  echoCancellation: Repeat,
  noiseSuppression: AudioWaveform,
  autoGainControl: SlidersHorizontal,
}

function DiagnosticRow({ icon: Icon, label, status, statusText, detail }: {
  icon: LucideIcon
  label: string
  status: StatusIcon
  statusText: string
  /** 有問題時直接寫在列下方的說明。 */
  detail?: string
}) {
  return (
    <li className="vedute-menu-item flex-wrap" data-static="">
      <Icon className="size-4 shrink-0" aria-hidden="true" />
      <span className="min-w-0 flex-1">{label}</span>
      {/* 狀態圖示：滑過、聚焦或點一下顯示狀態文字 */}
      <InfoHint icon={status.icon} label={`${label}: ${statusText}`} className={status.tone}>{statusText}</InfoHint>
      {detail ? <span className="basis-full ps-6.5 text-error">{detail}</span> : null}
    </li>
  )
}

/**
 * 語音設定小卡：每列由左而右是圖示｜文字｜狀態。點「自動送出」整張小卡從右側滑入換成「開／關」兩個選項，
 * 選好或按返回再滑回來（2026-12-20）。
 */
function VoiceSettings({ autoSend, onAutoSend, diagnostics }: {
  /** undefined：即時語音中沒有自動送出可設定。 */
  autoSend: boolean | undefined
  onAutoSend: (on: boolean) => void
  diagnostics: BargeInStatus
}) {
  const t = useT()
  const [view, setViewState] = useState<'main' | 'autoSend'>('main')
  // 第一次打開不滑；之後往下一層從右滑入、返回從左滑入
  const [enter, setEnter] = useState<'forward' | 'back' | undefined>(undefined)
  function setView(next: 'main' | 'autoSend') {
    setEnter(next === 'main' ? 'back' : 'forward')
    setViewState(next)
  }
  if (view === 'autoSend' && autoSend !== undefined) {
    return (
      <div className="vedute-menu-panel" data-enter={enter} role="radiogroup" aria-label={t('voice.autoSend')}>
        <button type="button" className="vedute-menu-item w-full text-start" onClick={() => setView('main')}>
          <ChevronLeft className="size-4 shrink-0" aria-hidden="true" />
          <span className="min-w-0 flex-1">{t('voice.autoSend')}</span>
          <span className="sr-only">{t('voice.back')}</span>
        </button>
        <div className="vedute-menu-separator" aria-hidden="true" />
        {([true, false] as const).map((on) => (
          <button key={String(on)} type="button" role="radio" aria-checked={autoSend === on}
            className="vedute-menu-item w-full text-start" onClick={() => {
              onAutoSend(on)
              setView('main')
            }}>
            <span className="size-4 shrink-0" aria-hidden="true">{autoSend === on ? <Check className="size-4" /> : null}</span>
            <span className="min-w-0 flex-1">{t(on ? 'voice.autoSend.on' : 'voice.autoSend.off')}</span>
          </button>
        ))}
      </div>
    )
  }
  return (
    <div className="vedute-menu-panel" data-enter={enter}>
      {autoSend !== undefined ? (
        <button type="button" className="vedute-menu-item w-full text-start" aria-haspopup="true" onClick={() => setView('autoSend')}>
          <Timer className="size-4 shrink-0" aria-hidden="true" />
          <span className="min-w-0 flex-1">{t('voice.autoSend')}</span>
          <span className="type-note shrink-0 text-ink-soft">{t(autoSend ? 'voice.autoSend.on' : 'voice.autoSend.off')}</span>
          <ChevronRight className="size-4 shrink-0 text-ink-soft" aria-hidden="true" />
        </button>
      ) : null}
      <AudioDiagnostics status={diagnostics} />
    </div>
  )
}

function AudioDiagnostics({ status }: { status: BargeInStatus }) {
  const t = useT()
  const { microphone, echoRisk, failure } = status
  return (
    <section aria-label={t('voice.audio.title')} data-testid="voice-audio-diagnostics">
      <div className="vedute-menu-separator" aria-hidden="true" />
      {/* 每列由左而右：圖示｜名稱｜狀態。正常狀態只用圖示（文字給螢幕閱讀器與 hover），有問題才把說明寫出來 */}
      <ul className="flex flex-col text-ink">
        <DiagnosticRow icon={Ear} label={t('voice.audio.monitor')} status={MONITOR_ICON[status.state]}
          statusText={t(MONITOR_STATE[status.state])}
          detail={status.state === 'failed' ? `${t(MONITOR_STATE[status.state])}${failure ? ` (${failure})` : ''}` : undefined} />
        {microphone
          ? PROCESSING_FEATURES.map((f) => (
              <DiagnosticRow key={f} icon={FEATURE_ICON[f]} label={FEATURE_LABEL[f]}
                status={FEATURE_STATUS_ICON[microphone.features[f].status]}
                statusText={t(FEATURE_STATUS[microphone.features[f].status])} />
            ))
          : null}
        {echoRisk === 'high' ? (
          <li className="vedute-menu-item text-error" data-static="">
            <TriangleAlert className="size-4 shrink-0" aria-hidden="true" />
            <span>{t('voice.audio.echoHigh')}</span>
          </li>
        ) : null}
      </ul>
    </section>
  )
}

export function VoiceControls({
  language,
  onSource,
  disabled,
  realtime,
  textComposer,
  onConverseChange,
  onLiveChange,
  onReplayChange,
}: {
  language: string
  onSource: (source: RecognitionSource) => void
  disabled?: boolean
  realtime?: RealtimeHost
  textComposer?: { input: ReactNode; sendButton: ReactNode }
  /** 語音對話（輪流或即時）開始與結束：對話頁據此停用訊息編輯（S-02.5）。 */
  onConverseChange?: (active: boolean) => void
  /** 即時語音進行中：頁首的隱私鎖頭據此多顯示語音那一段。 */
  onLiveChange?: (live: boolean) => void
  /** 語音對話中提供每則訊息旁的重播；不在語音對話時為 undefined。 */
  onReplayChange?: (replay: ((text: string) => void) | undefined) => void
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
  const hasText = useAuiState((s) => s.composer.text.trim().length > 0)
  const dictating = v.mode === 'dictate' && v.phase === 'listening'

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

  // 文字是預設模式；輸入框空白時，送出鈕的位置換成「切換到語音對話」，一有字就換回送出（#1025，2026-12-20）
  useEffect(() => {
    onLiveChange?.(live)
  }, [live, onLiveChange])
  // useVoice 每次渲染都給新的函式：用 ref 保留最新的一個，交出去的重播函式才會穩定，不會讓父層一直重繪
  const replayRef = useRef(v.replayText)
  useEffect(() => {
    replayRef.current = v.replayText
  })
  const replayText = useCallback((text: string) => replayRef.current(text), [])
  // 重播一直提供（文字模式也可以），只有即時語音進行中不行：那時聲音由伺服器播放
  const offerReplay = !live
  useEffect(() => {
    onReplayChange?.(offerReplay ? replayText : undefined)
  }, [offerReplay, replayText, onReplayChange])

  const toast: ToastNotification | null = notice && notice !== 'permission'
    ? { id: notice, kind: INFO_NOTICES.includes(notice) ? 'info' : 'error', message: t(`voice.notice.${notice}`) }
    : null

  const toVoice = (
    <VeduteButton variant="icon" className="vedute-dialogue-mic" aria-label={t('voice.mode.toVoice')}
      disabled={disabled || (rt.available && replyPending)} onClick={toggleConversation}>
      <AudioLines aria-hidden />
    </VeduteButton>
  )

  return (
    <div
      className="flex w-full min-w-0 flex-col gap-2"
      data-testid="voice-controls"
      onInputCapture={(event) => {
        const target = event.target
        if (target instanceof HTMLTextAreaElement || target instanceof HTMLInputElement) {
          v.stopDictationForEdit()
        }
      }}
    >
      {converse ? (
        // 語音對話：只佔一列——狀態（圖示、波形、倒數與當下需要的小按鈕）｜設定｜■ 結束並回到文字
        <div className="flex items-center gap-1.5 md:gap-3" data-testid="voice-row">
          <div className="flex min-h-11 min-w-0 flex-1 items-center gap-2 ps-2">
            <VoiceState phase={live ? rt.phase : v.phase} countdown={v.countdown} speaking={speaking} />
            {speaking ? (
              <VeduteButton variant="icon" aria-label={t('voice.stopSpeaking')} onClick={live ? rt.interrupt : v.stopSpeaking}>
                <VolumeX aria-hidden />
              </VeduteButton>
            ) : null}
            {/* 自動送出關閉時才需要手動送出；開著時偵測到停頓就會自己送 */}
            {!live && !v.autoSend && (v.phase === 'listening' || v.phase === 'review') ? (
              <VeduteButton variant="icon" aria-label={t('voice.sendNow')} onClick={v.sendNow}><Send aria-hidden /></VeduteButton>
            ) : null}
            {!live && (v.phase === 'countdown' || v.phase === 'review') ? (
              <VeduteButton variant="icon" aria-label={t('voice.notDone')} onClick={v.keepListening}><Mic aria-hidden /></VeduteButton>
            ) : null}
          </div>
          <IconPopover label={t('voice.settings')} icon={Settings}>
            <VoiceSettings
              autoSend={live ? undefined : v.autoSend}
              onAutoSend={v.setAutoSend}
              diagnostics={live
                ? { state: rt.phase === 'connecting' ? 'starting' : 'monitoring', microphone: rt.microphone }
                : v.audioStatus}
            />
          </IconPopover>
          {/* ■ 結束語音對話、回到文字模式（2026-12-20：拿掉另一顆鍵盤鈕） */}
          <VeduteButton variant="icon" className="vedute-dialogue-send" aria-label={t('voice.mode.toText')} onClick={toggleConversation}>
            <Square aria-hidden />
          </VeduteButton>
        </div>
      ) : textComposer ? (
        // 文字模式：麥克風只是聽寫，辨識的字填進同一個輸入框，按鈕本身顯示錄音中
        <div className="flex items-end gap-1.5 md:gap-3">
          {textComposer.input}
          <VeduteButton variant="icon" className="vedute-dialogue-mic"
            aria-label={dictating ? t('voice.dictate.stop') : t('voice.dictate.start')} aria-pressed={dictating}
            disabled={disabled} onClick={v.toggleDictate}>
            {dictating ? <Square aria-hidden /> : <Mic aria-hidden />}
          </VeduteButton>
          {hasText ? textComposer.sendButton : toVoice}
        </div>
      ) : null}

      {status ? (
        // 狀態只給螢幕閱讀器：畫面上靠圖示與按鈕狀態表達，不寫說明文字（DESIGN.md 各情境）
        <p role="status" aria-live="polite" className="sr-only">
          {status}
        </p>
      ) : null}

      {notice === 'permission' ? (
        // 麥克風權限被拒維持 Alert（會持續存在的狀態）；其他一次性的提示用 Toast（DESIGN.md「怎麼選」）
        <Alert role="status" variant="destructive">
          <AlertDescription className="flex flex-wrap items-center justify-between gap-2">
            <span>{t('voice.notice.permission')}</span>
            <Button type="button" size="sm" variant="ghost" onClick={dismissNotice}>
              {t('voice.dismiss')}
            </Button>
          </AlertDescription>
        </Alert>
      ) : null}
      <Toast notification={toast} dismissLabel={t('voice.dismiss')} onDismiss={dismissNotice} placement="anchor" />
    </div>
  )
}

/** 語音對話中間的狀態：只用圖示、波形與倒數環表示，不寫文字。 */
function VoiceState({ phase, countdown, speaking }: { phase: VoicePhase | RealtimePhase; countdown: number; speaking: boolean }) {
  const listening = phase === 'listening' || phase === 'countdown' || phase === 'review'
  if (speaking) {
    return (
      <span className="flex items-center gap-2 text-caeruleum" aria-hidden="true" data-voice-state="speaking">
        <Volume2 className="size-5" />
        <Wave />
      </span>
    )
  }
  if (listening) {
    return (
      <span className="flex items-center gap-2 text-chalk" aria-hidden="true" data-voice-state="listening">
        <Mic className="size-5" />
        {phase === 'countdown' ? <CountdownRing value={countdown} /> : <Wave />}
      </span>
    )
  }
  return (
    <span className="flex items-center gap-2 text-ink-soft" aria-hidden="true" data-voice-state="idle">
      <Ellipsis className="size-5" />
    </span>
  )
}

/** 簡單的 CSS 條狀波形：不量音量，只表示正在收音或播放。 */
function Wave() {
  return (
    <span className="vedute-voice-wave flex h-5 items-center gap-0.5">
      <span className="h-2 w-1 rounded-full bg-current" />
      <span className="h-4 w-1 rounded-full bg-current" />
      <span className="h-3 w-1 rounded-full bg-current" />
      <span className="h-5 w-1 rounded-full bg-current" />
      <span className="h-2 w-1 rounded-full bg-current" />
    </span>
  )
}

/** 等待自動送出的倒數環：剩下的比例畫成圓弧。 */
function CountdownRing({ value }: { value: number }) {
  const t = useT()
  const length = 2 * Math.PI * 9
  return (
    <span role="progressbar" aria-label={t('voice.status.countdown')} aria-valuemin={0} aria-valuemax={100}
      aria-valuenow={Math.round(value * 100)} className="flex size-6 items-center justify-center">
      <svg viewBox="0 0 24 24" className="size-6 -rotate-90" aria-hidden="true">
        <circle cx="12" cy="12" r="9" fill="none" stroke="currentColor" strokeOpacity="0.25" strokeWidth="2" />
        <circle cx="12" cy="12" r="9" fill="none" stroke="currentColor" strokeWidth="2"
          strokeDasharray={length} strokeDashoffset={length * (1 - value)} />
      </svg>
    </span>
  )
}
