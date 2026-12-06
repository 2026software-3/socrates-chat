import { useCallback, useEffect, useRef, useState } from 'react'
import type { MicrophoneDiagnostics } from '@/features/chat/voice/audio/microphone'
import {
  createRealtimeSession,
  type RealtimeCloseReason,
  type RealtimePhase,
  type RealtimeSession,
  type RealtimeTurnNotice,
} from '@/features/chat/voice/realtime/realtime-session'
import type { VoiceTurn, VoiceTurns } from '@/features/chat/voice/realtime/voice-turn'

export type RealtimeHost = {
  conversationId: string
  /** 學生目前的介面語言；語音開始後換了語言就結束這場語音，重新開始時改用新語言。 */
  language: string
  turns: VoiceTurns
  appendStudent: (text: string, options: { followUp: boolean }) => void
  onSettled: () => void
}

export type RealtimeNotice =
  | 'realtimeLost'
  | 'replyFailed'
  | 'classroomUnavailable'
  | 'permission'
  | 'device'
  | 'unavailable'
  | RealtimeTurnNoticeKey

/** 語音還在進行時的提醒（會話沒有結束）；學生說下一句話就自動收起來。 */
type RealtimeTurnNoticeKey = 'noSpeech' | 'recognitionFailed' | 'turnRetry' | 'reconnected'

const TURN_NOTICES: Record<RealtimeTurnNotice, RealtimeTurnNoticeKey> = {
  noSpeech: 'noSpeech',
  recognitionFailed: 'recognitionFailed',
  turnFailed: 'turnRetry',
  reconnected: 'reconnected',
}
const TRANSIENT_NOTICES: RealtimeNotice[] = Object.values(TURN_NOTICES)

export function useRealtimeVoice(host: RealtimeHost | undefined, interruptible: boolean, onUnreachable: () => void) {
  const [active, setActive] = useState(false)
  const [phase, setPhase] = useState<RealtimePhase>('connecting')
  const [notice, setNotice] = useState<RealtimeNotice>()
  const [failed, setFailed] = useState(false)
  const [microphone, setMicrophone] = useState<MicrophoneDiagnostics>()

  const sessionRef = useRef<RealtimeSession>(undefined)
  const sessionLanguageRef = useRef<string>(undefined)
  const turnRef = useRef<VoiceTurn>(undefined)
  const unansweredRef = useRef(false)
  const fallbackRef = useRef(onUnreachable)
  const interruptibleRef = useRef(interruptible)

  useEffect(() => {
    fallbackRef.current = onUnreachable
  })

  useEffect(() => {
    interruptibleRef.current = interruptible
    sessionRef.current?.setInterruptible(interruptible)
  }, [interruptible])

  const endTurn = useCallback(() => {
    turnRef.current?.end()
    turnRef.current = undefined
  }, [])

  const start = useCallback(() => {
    if (!host || sessionRef.current) return
    setNotice(undefined)
    setActive(true)
    unansweredRef.current = false
    sessionLanguageRef.current = host.language
    sessionRef.current = createRealtimeSession(
      host.conversationId,
      host.language,
      {
        onPhase: setPhase,
        onMicrophone: setMicrophone,
        onNotice: (turnNotice) => setNotice(TURN_NOTICES[turnNotice]),
        onTranscript(text) {
          // 學生又說話了：上一個「沒聽到／再說一次」的提醒已經過時
          setNotice((current) => (current && TRANSIENT_NOTICES.includes(current) ? undefined : current))
          endTurn()
          turnRef.current = host.turns.begin()
          host.appendStudent(text, { followUp: unansweredRef.current })
          unansweredRef.current = true
        },
        onReplyDelta(text) {
          unansweredRef.current = false
          turnRef.current?.push(text)
        },
        onReplyEnd: endTurn,
        onReplyFailed() {
          turnRef.current?.fail()
          turnRef.current = undefined
        },
        onSettled: () => host.onSettled(),
        onClosed(reason: RealtimeCloseReason) {
          sessionRef.current = undefined
          endTurn()
          setActive(false)
          if (reason === 'unreachable') {
            setFailed(true)
            fallbackRef.current()
          } else {
            setNotice(reason === 'lost' ? 'realtimeLost' : reason)
            if (reason === 'lost' || reason === 'replyFailed' || reason === 'classroomUnavailable') host.onSettled()
          }
        },
      },
      interruptibleRef.current,
    )
  }, [endTurn, host])

  const stop = useCallback(() => {
    sessionRef.current?.close()
    sessionRef.current = undefined
    endTurn()
    setActive(false)
    setNotice((current) => (current && TRANSIENT_NOTICES.includes(current) ? undefined : current))
  }, [endTurn])

  const language = host?.language
  useEffect(() => {
    if (sessionRef.current && language !== sessionLanguageRef.current) stop()
  }, [language, stop])

  useEffect(
    () => () => {
      sessionRef.current?.close()
      sessionRef.current = undefined
      turnRef.current?.end()
    },
    [],
  )

  return {
    available: host !== undefined && !failed,
    active,
    phase,
    notice,
    microphone,
    start,
    stop,
    interrupt: () => sessionRef.current?.interrupt(),
    dismissNotice: () => setNotice(undefined),
  }
}
