import { useMemo } from 'react'
import type { ArgumentTree, ArgumentTreeView } from '@/features/chat/argument-tree'
import { usePollJob } from '@/lib/ai-jobs'
import { markAiUsageStale } from '@/lib/ai-usage-events'
import { api } from '@/lib/api'
import type { PollSpec } from '@/lib/poll-store'

const POLL_MS = 1000
const MAX_POLL_MS = 15 * 60 * 1000

export type ArgumentTreeState =
  | { kind: 'loading' | 'pending' | 'failed' | 'slow' }
  | { kind: 'ready'; tree: ArgumentTree; promptVersion: string | null }
  | { kind: 'error'; error: unknown }

function treeSpec(conversationId: string, postFirst: boolean): PollSpec<ArgumentTreeView> {
  const path = '/api/conversations/' + conversationId + '/argument-tree'
  let posted = !postFirst
  const post = async (signal: AbortSignal) => {
    try {
      return await api.post<ArgumentTreeView>(path, undefined, signal)
    } finally {
      markAiUsageStale()
    }
  }
  return {
    fetch: async (signal) => {
      if (!posted) {
        posted = true
        return post(signal)
      }
      const result = await api.get<ArgumentTreeView>(path, signal)
      return result.status === 'missing' ? post(signal) : result
    },
    next: (r) => (r.status === 'pending' ? 'poll-limited' : 'done'),
    intervalMs: POLL_MS,
    maxMs: MAX_POLL_MS,
  }
}

/** 讀取已保存的邏輯樹，沒有才開始產生並輪詢。`enabled` 為 false 時不發任何請求。 */
export function useArgumentTree(conversationId: string, enabled: boolean) {
  const spec = useMemo(() => treeSpec(conversationId, false), [conversationId])
  const { state: poll, restart } = usePollJob(enabled ? `argtree:${conversationId}` : null, spec)

  const state: ArgumentTreeState = poll.error !== undefined ? { kind: 'error', error: poll.error }
    : poll.data?.status === 'ready' && poll.data.tree ? { kind: 'ready', tree: poll.data.tree, promptVersion: poll.data.prompt_version }
    : poll.data?.status === 'failed' ? { kind: 'failed' }
    : poll.timedOut ? { kind: 'slow' }
    : poll.data ? { kind: 'pending' }
    : { kind: 'loading' }

  return {
    state,
    polling: poll.polling,
    /** 重新讀取已保存的狀態。 */
    check: () => restart({}),
    /** 失敗後重新產生。 */
    retry: () => restart({ spec: treeSpec(conversationId, true) }),
  }
}
