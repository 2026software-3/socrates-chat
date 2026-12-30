import { createContext, useCallback, useContext, useEffect, useRef, useState, useSyncExternalStore, type ReactNode } from 'react'
import { PollStore, type PollSpec, type PollState } from '@/lib/poll-store'

export type ActiveJob = {
  id: string
  kind: 'reply' | 'summary' | 'radar' | 'argument_tree' | 'summary_translation' | 'regroup' | 'summary_translation_view' | 'topic_dimensions' | 'achievement_translation' | 'classroom_ai_verify'
  status: 'pending' | 'ready' | 'failed'
  label_key: string
  scope: { conversation_id?: string; activity_id?: string; topic_id?: string; classroom_id?: string; achievement_id?: string }
  started_at: string
  finished_at: string | null
  retryable: boolean
}

const AiJobsContext = createContext<PollStore | null>(null)

export function AiJobsProvider({ userKey, children }: { userKey?: string; children: ReactNode }) {
  const [store] = useState(() => new PollStore())
  useEffect(() => {
    const resume = () => store.resumeInterrupted()
    window.addEventListener('online', resume)
    window.addEventListener('focus', resume)
    return () => {
      window.removeEventListener('online', resume)
      window.removeEventListener('focus', resume)
      store.dispose()
    }
  }, [store, userKey])
  return <AiJobsContext.Provider value={store}>{children}</AiJobsContext.Provider>
}

export function useAiJobsStore(): PollStore | null {
  return useContext(AiJobsContext)
}

export function usePollJob<T>(key: string | null, spec: PollSpec<T>) {
  const global = useAiJobsStore()
  const [local] = useState(() => (global ? null : new PollStore()))
  const store = global ?? local!
  const specRef = useRef(spec)
  specRef.current = spec

  useEffect(() => {
    if (key !== null) store.watch(key, specRef.current, { refresh: true })
  }, [store, key])
  useEffect(() => () => local?.dispose(), [local])

  const state = useSyncExternalStore(store.subscribe, () => store.get<T>(key)) as PollState<T>

  const restart = useCallback(
    (opts: { data?: T; spec?: PollSpec<T>; keep?: boolean } = {}) => {
      if (key !== null) store.restart(key, { spec: specRef.current, ...opts })
    },
    [store, key],
  )
  return { state, restart }
}

export function usePollState<T>(key: string): PollState<T> {
  const store = useAiJobsStore()
  const fallback = useRef(new PollStore()).current
  const s = store ?? fallback
  return useSyncExternalStore(s.subscribe, () => s.get<T>(key)) as PollState<T>
}
