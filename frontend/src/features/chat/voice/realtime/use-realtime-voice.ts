import { useCallback, useEffect, useRef, useState } from 'react'
import type { MicrophoneDiagnostics } from '@/features/chat/voice/audio/microphone'
import {
  createRealtimeSession,
  type RealtimeCloseReason,
  type RealtimePhase,
  type RealtimeSession,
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

export type RealtimeNotice = 'realtimeLost' | 'replyFailed' | 'classroomUnavailable' | 'permission' | 'device' | 'unavailable'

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
        onTranscript(text) {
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
