import { http, HttpResponse } from 'msw'
import { makeDetail, makeMessage, makeRadarState, makeSummary } from '@/features/chat/test-data'
import type { ExplorationView } from '@/lib/types'

let failedOnce = false

export const explorationHandlers = [
  http.get('/api/conversations/explore-:count', ({ params }) => HttpResponse.json(makeDetail({ id: `explore-${String(params.count)}`, title: '合成探索討論', status: 'ended', ended_at: '2026-03-05T09:00:00Z' }, [makeMessage({ content: '我有自己的理由。' }), makeMessage({ id: 'm2', role: 'ai', content: '謝謝你的思考。' })]))),
  http.get('/api/conversations/explore-:count/summary', () => HttpResponse.json(makeSummary())),
  http.get('/api/conversations/explore-:count/radar', ({ params }) => {
    if (params.count === 'error' && !failedOnce) {
      failedOnce = true
      return HttpResponse.json({ error: { code: 'internal', request_id: 'e2e' } }, { status: 500 })
    }
    // 每一種說明都會出現的情境：標題與主張重複、已修正的論點、沒有分數上限；en、es 是同一份資料換介面語言
    const noted = ['noted', 'en', 'es'].includes(String(params.count))
    const count = ['error', 'identifier'].includes(String(params.count)) || noted ? 3 : Number(params.count)
    const exploration: ExplorationView = { schema_version: 'addc-exploration-v0.2', parameter_version: 'addc-v0.2-initial', experimental: true, status: 'partial', termination_reason: 'LEGACY_OR_USER_END', axes: Array.from({ length: count }, (_, i) => ({ branch_id: `branch-${i}`, label: `合成核心論點${i + 1}`, score: i === 0 ? 0 : i * 10, debt: i === 0 ? 10 : 0, stance_summary: `完整主張與理由 ${i + 1}`, evidence_refs: [], status: 'active' as const })), remaining_questions: count ? [{ id: 'debt1', branch_id: 'branch-0', question: '這個理由適用於哪些情況？', critical: true }] : [] }
    if (noted) {
      exploration.axis_cap = null
      Object.assign(exploration.axes[0]!, { label: '不可以直接生成完整答案', stance_summary: '不可以讓 AI 直接生成完整答案。', score: 185 })
      exploration.axes[1]!.status = 'superseded'
    }
    if (params.count === 'identifier') {
      Object.assign(exploration.axes[0]!, { label: 'choice_vs_determinism', stance_summary: '就算選擇受到過去影響，人仍然要為自己的決定負責。', score: 40 })
      Object.assign(exploration.axes[1]!, { label: 'moral_responsibility', stance_summary: '能不能負責，要看當時有沒有別的選擇。' })
    }
    return HttpResponse.json({ ...makeRadarState('unavailable'), exploration })
  }),
]
