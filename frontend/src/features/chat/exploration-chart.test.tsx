import { screen } from '@testing-library/react'
import { afterEach, describe, expect, it, vi } from 'vitest'
import { ExplorationChart } from './exploration-chart'
import { renderApp, makeMe, mockMe } from '@/test/render'
import type { ExplorationView } from '@/lib/types'

const make = (n: number): ExplorationView => ({ schema_version: 'addc-exploration-v0.2', parameter_version: 'initial', experimental: true, status: 'partial', termination_reason: null, remaining_questions: [], axes: Array.from({ length: n }, (_, i) => ({ branch_id: `b${i}`, label: `核心論點${i}`, score: i === 0 ? 0 : 25, debt: 10, stance_summary: `完整主張${i}`, evidence_refs: [], status: 'active' as const })) })

describe('ExplorationChart', () => {
  it.each([0, 1, 2, 3, 5, 9])('renders %i actual axes without inventing dimensions', async (n) => {
    renderApp(<ExplorationChart view={make(n)} />)
    await screen.findByText('探索成果')
    expect(screen.queryAllByTestId('exploration-axis')).toHaveLength(n)
    if (n >= 3 && n <= 8) {
      expect(screen.getByTestId('exploration-radar')).toBeInTheDocument()
      expect(screen.getByTestId('exploration-shape').getAttribute('points')?.split(' ')).toHaveLength(n)
    }
    else expect(screen.queryByTestId('exploration-radar')).not.toBeInTheDocument()
    if (n) expect(screen.getByText('完整主張0')).toBeInTheDocument()
    expect(screen.getByText(/不是完成率/)).toBeInTheDocument()
  })
})

it.each([['en', 'Exploration outcomes'], ['es', 'Resultados de exploración']] as const)('uses the account language (%s)', async (lang, title) => {
  mockMe(makeMe({ student: true }, { language: lang }))
  renderApp(<ExplorationChart view={make(3)} />)
  expect(await screen.findByRole('heading', { name: title })).toBeInTheDocument()
})


afterEach(() => vi.unstubAllEnvs())
it('keeps the radar axis cutoff configurable for local experiments', async () => {
  vi.stubEnv('VITE_EXPLORATION_RADAR_MAX_AXES', '10')
  renderApp(<ExplorationChart view={make(9)} />)
  await screen.findByText('探索成果')
  expect(screen.getByTestId('exploration-radar')).toBeInTheDocument()
})
it('marks a line the student has since replaced as revised and keeps it on the map', async () => {
  const view = make(3)
  view.axes[0]!.status = 'superseded'
  renderApp(<ExplorationChart view={view} />)
  await screen.findByText('探索成果')
  expect(screen.getAllByTestId('exploration-axis')).toHaveLength(3)
  const marks = screen.getAllByTestId('exploration-superseded')
  expect(marks).toHaveLength(1)
  expect(marks[0]).toHaveTextContent('已修正')
  expect(screen.getAllByTestId('exploration-axis')[0]).toContainElement(marks[0]!)
})

it('does not tell the student which internal rule ended the discussion', async () => {
  renderApp(<ExplorationChart view={{ ...make(3), termination_reason: 'MODEL_THRESHOLD_TOPIC_FINISHED' }} />)
  await screen.findByText('探索成果')
  expect(screen.queryByText(/模型|收尾/)).not.toBeInTheDocument()
})

it('shows uncapped axis evidence above 100 without a percentage denominator or clipping', async () => {
  mockMe(makeMe({ student: true }))
  const view = make(1)
  view.axes[0]!.score = 185
  renderApp(<ExplorationChart view={{ ...view, axis_cap: null }} />)
  expect(await screen.findByText('核心論點0: 185')).toBeInTheDocument()
  expect(screen.getAllByTestId('exploration-axis')).toHaveLength(1)
  expect(screen.queryByText(/185 \/ 100/)).not.toBeInTheDocument()
  expect(screen.getByText('圖表畫到 185 分，這不是分數上限。')).toBeInTheDocument()
})

it('shows a student no internal numbers or notes meant for developers', async () => {
  const view = make(2)
  view.termination_reason = 'LEGACY_OR_USER_END'
  view.remaining_questions = [{ id: 'q1', branch_id: 'b0', question: '這適用於哪些情況？', critical: true }, { id: 'q2', branch_id: 'b1', question: '有沒有例外？', critical: false }]
  renderApp(<ExplorationChart view={view} />)
  expect(await screen.findByText('還可以想想：這適用於哪些情況？')).toBeInTheDocument()
  expect(screen.getByText('有沒有例外？')).toBeInTheDocument()
  expect(screen.getByText('核心論點1: 25 / 100')).toBeInTheDocument()
  expect(screen.getByText('完整主張1')).toBeInTheDocument()
  expect(screen.queryByText(/債務|實驗預覽|參數|既有對話規則|重要未解問題/)).not.toBeInTheDocument()
})

it.each([
  ['不可以讓 AI 直接生成完整答案', '不可以讓 AI 直接生成完整答案。', '不可以讓 AI 直接生成完整答案'],
  ['不可以直接生成完整答案', '不可以讓 AI 直接生成完整答案。', '不可以讓 AI 直接生成完整答案'],
  ['說謊有時是對的', '我認為說謊有時是對的。', '我認為說謊有時是對的'],
  ['Lying is sometimes right', 'I think that lying is sometimes right.', 'I think that lying is sometimes right'],
  ['Mentir a veces es correcto', 'Creo que mentir a veces es correcto.', 'Creo que mentir a veces es correcto'],
])('shows a label and a claim that say the same thing once (%s / %s)', async (label, claim, shown) => {
  const view = make(1)
  Object.assign(view.axes[0]!, { label, stance_summary: claim })
  renderApp(<ExplorationChart view={view} />)
  const axis = await screen.findByTestId('exploration-axis')
  expect(axis.textContent).toBe(`${shown}: 0 / 100`)
})

it.each([
  ['可以說謊', '不可以說謊'],
  ['不可以說謊', '不，可以說謊'],
  ['人有自由意志', '人有自由意志？'],
  ['說謊是對的', '說謊有時是對的'],
  ['我不寫答案', '我不讓 AI 寫答案'],
  ['學生可以寫答案', '學生可以讓 AI 寫答案'],
  ['不可以讓 AI 寫答案', '不可以寫答案'],
  ['自由意志', '自由意志不存在'],
  ['Lying is right', 'Lying is not right'],
  ['公平', '每個人都該得到一樣的機會'],
])('keeps both when a label and a claim may differ (%s / %s)', async (label, claim) => {
  const view = make(1)
  Object.assign(view.axes[0]!, { label, stance_summary: claim })
  renderApp(<ExplorationChart view={view} />)
  const axis = await screen.findByTestId('exploration-axis')
  expect(axis.textContent).toBe(`${label}: 0 / 100${claim}`)
})

it('says in plain words when the analysis is unfinished or found no main point', async () => {
  renderApp(<ExplorationChart view={make(0)} />)
  expect(await screen.findByText('有些內容還沒分析完。')).toBeInTheDocument()
  expect(screen.getByText('這場對話還整理不出主要論點。')).toBeInTheDocument()
})
