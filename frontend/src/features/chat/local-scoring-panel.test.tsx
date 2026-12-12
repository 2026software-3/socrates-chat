import { render, screen } from '@testing-library/react'
import { expect, it } from 'vitest'
import { ScorePlot } from './local-scoring-panel'

it('leaves rejected turns as gaps and preserves real zero measurements', () => {
  render(<ScorePlot metric="h" label="H" threshold={0.8} rows={[
    { revision: 1, scores: { p: 0, d: 0, h: 0, f: 0.1 } },
    { revision: 2, scores: null, reason: 'invalid_schema' },
    { revision: 3, scores: { p: 5, d: 10, h: 0.35, f: 0.2 } },
  ]} />)
  expect(screen.getAllByTestId('score-point')).toHaveLength(2)
  expect(screen.getByTestId('score-line').getAttribute('d')).toMatch(/^M[^M]+M/)
  expect(screen.getByText(/0.800/)).toBeInTheDocument()
  expect(screen.getByLabelText(/2.*invalid_schema/)).toBeInTheDocument()
})
import { afterEach, vi } from 'vitest'
import { api, ApiError } from '@/lib/api'
import { LocalScoringLayout } from './local-scoring-panel'

afterEach(() => {
  window.history.replaceState({}, '', '/')
  vi.restoreAllMocks()
  vi.unstubAllEnvs()
})

it('does not fetch developer data without explicit opt-in', () => {
  const get = vi.spyOn(api, 'get')
  render(<LocalScoringLayout conversationId="test"><p>對話</p></LocalScoringLayout>)
  expect(screen.getByText('對話')).toBeInTheDocument()
  expect(screen.queryByRole('complementary')).not.toBeInTheDocument()
  expect(get).not.toHaveBeenCalled()
})

it('stays hidden in a production build when the server has no local exploration', async () => {
  vi.stubEnv('DEV', false)
  window.history.replaceState({}, '', '/?addcDebug=1')
  const get = vi.spyOn(api, 'get').mockRejectedValue(new ApiError(404, 'not_found', ''))
  render(<LocalScoringLayout conversationId="test">對話</LocalScoringLayout>)
  await vi.waitFor(() => expect(get).toHaveBeenCalledTimes(1))
  expect(screen.getByText('對話')).toBeInTheDocument()
  expect(screen.queryByRole('complementary')).not.toBeInTheDocument()
})

it('shows debug scores in a production build when the server provides them (staging unlock)', async () => {
  vi.stubEnv('DEV', false)
  window.history.replaceState({}, '', '/?addcDebug=1')
  vi.spyOn(api, 'get').mockResolvedValue({
    prompt_version: 'test-version', score_series: [],
    snapshot: { candidate: 'EXPLORING', scores: { p: 0, d: 0, h: 0, f: 0.12 }, parameters: { stagnation_threshold: 0.8, ready_threshold: 0.7 } },
  })
  render(<LocalScoringLayout conversationId="test">對話</LocalScoringLayout>)
  expect(await screen.findByText('尚無評分回合。')).toBeInTheDocument()
  expect(screen.getByRole('complementary')).toBeInTheDocument()
})

it('loads owner debug scores only when explicitly enabled locally', async () => {
  vi.stubEnv('DEV', true)
  window.history.replaceState({}, '', '/?addcDebug=1')
  const get = vi.spyOn(api, 'get').mockResolvedValue({
    prompt_version: 'test-version', score_series: [],
    snapshot: { candidate: 'EXPLORING', scores: { p: 0, d: 0, h: 0, f: 0.12 }, parameters: { stagnation_threshold: 0.8, ready_threshold: 0.7 } },
  })
  render(<LocalScoringLayout conversationId="test">對話</LocalScoringLayout>)
  expect(await screen.findByText('尚無評分回合。')).toBeInTheDocument()
  expect(get).toHaveBeenCalledWith('/api/conversations/test/exploration/debug', expect.any(AbortSignal))
  expect(screen.getAllByRole('img')).toHaveLength(3)
})

it('reports unavailable local mode without fabricating zero scores', async () => {
  vi.stubEnv('DEV', true)
  window.history.replaceState({}, '', '/?addcDebug=1')
  vi.spyOn(api, 'get').mockRejectedValue(new ApiError(404, 'not_found', ''))
  render(<LocalScoringLayout conversationId="test">對話</LocalScoringLayout>)
  expect(await screen.findByText('此對話未啟用本地探索模式。')).toBeInTheDocument()
  expect(screen.queryByRole('img')).not.toBeInTheDocument()
})
it('plots uncapped raw evidence and keeps missing raw values as gaps', () => {
  render(<ScorePlot metric="p_raw" label="P raw" rows={[
    { revision: 1, scores: { p: 100, p_raw: 105, d: 20, h: 0.3, f: 0.2 } },
    { revision: 2, scores: { p: 100, d: 20, h: 0.3, f: 0.2 } },
    { revision: 3, scores: { p: 100, p_raw: 185, d: 20, h: 0.3, f: 0.2 } },
  ]} />)
  expect(screen.getAllByTestId('score-point')).toHaveLength(2)
  expect(screen.getByText('回合 3: 185')).toBeInTheDocument()
  expect(screen.getByTestId('score-line').getAttribute('d')).toMatch(/^M[^M]+M/)
})

it('binds the local P graph to raw evidence and displays its decision input separately', async () => {
  vi.stubEnv('DEV', true)
  window.history.replaceState({}, '', '/?addcDebug=1')
  vi.spyOn(api, 'get').mockResolvedValue({
    prompt_version: 'test-version',
    mathematics: { p_raw: 185, p_total: 100, p_effective: 0.9179, theta_p: 1, tau_p: 40 },
    score_series: [{ revision: 1, scores: { p: 100, p_raw: 185, d: 0, h: 0.4, f: 0.5 } }],
    snapshot: { candidate: 'EXPLORING', scores: { p: 100, d: 0, h: 0.4, f: 0.5 }, parameters: { stagnation_threshold: 0.8, ready_threshold: 0.7 } },
  })
  render(<LocalScoringLayout conversationId="test">對話</LocalScoringLayout>)
  expect(await screen.findByRole('heading', { name: 'P_raw · 原始探索成果' })).toBeInTheDocument()
  expect(screen.getByText(/P_total（決策輸入）100/)).toBeInTheDocument()
  expect(screen.getByText('回合 1: 185')).toBeInTheDocument()
})
it('shows available P/D but leaves unobserved H/F blank with an explanation', async () => {
  vi.stubEnv('DEV', true)
  window.history.replaceState({}, '', '/?addcDebug=1')
  vi.spyOn(api, 'get').mockResolvedValue({
    prompt_version: 'test-version',
    score_series: [{ revision: 1, scores: { p: 15, d: 0, h: null, f: null }, reason: 'H_AND_F_UNOBSERVED' }],
    snapshot: { candidate: 'EXPLORING', scores: { p: 15, d: 0, h: 0.2, f: 0.3 }, parameters: { stagnation_threshold: 0.8, ready_threshold: 0.7 } },
  })
  render(<LocalScoringLayout conversationId="test">Conversation</LocalScoringLayout>)
  expect(await screen.findByText('H_AND_F_UNOBSERVED', { selector: 'span' })).toBeInTheDocument()
  expect(screen.getByText('P／D 已計入；H／F 未觀測')).toBeInTheDocument()
  expect(screen.getAllByText('—')).toHaveLength(2)
  expect(screen.getAllByTestId('score-point')).toHaveLength(2)
})
it('shows Phase A goals and conflicts only in the opted-in developer panel', async () => {
  vi.stubEnv('DEV', true)
  window.history.replaceState({}, '', '/?addcDebug=1')
  vi.spyOn(api, 'get').mockResolvedValue({
    prompt_version: 'phase-a', strategy: { q_enabled: false, conflicts: ['NO_VALID_TARGET_BELOW_GLOBAL_THRESHOLD'], analysis: { decision: { strategy: 'TRANSITION' } } }, score_series: [],
    snapshot: { candidate: 'EXPLORING', scores: { p: 0, d: 0, h: 0, f: 0.12 }, parameters: { stagnation_threshold: 0.8, ready_threshold: 0.7 } },
  })
  render(<LocalScoringLayout conversationId="test">Conversation</LocalScoringLayout>)
  expect(await screen.findByText('探索策略（Phase A；Q 未啟用）')).toBeInTheDocument()
  expect(screen.getByText(/NO_VALID_TARGET_BELOW_GLOBAL_THRESHOLD/)).toBeInTheDocument()
})
