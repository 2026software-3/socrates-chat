import { screen } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { afterEach, describe, expect, it, vi } from 'vitest'
import { ExplorationChart } from './exploration-chart'
import { renderApp, makeMe, mockMe } from '@/test/render'
import type { ExplorationView } from '@/lib/types'

const make = (n: number): ExplorationView => ({ schema_version: 'addc-exploration-v0.2', parameter_version: 'initial', experimental: true, status: 'partial', termination_reason: null, remaining_questions: [], axes: Array.from({ length: n }, (_, i) => ({ branch_id: `b${i}`, label: `核心論點${i}`, score: i === 0 ? 0 : 25, debt: 10, stance_summary: `完整主張${i}`, evidence_refs: [], status: 'active' as const })) })

const openInfo = async (name = '說明') => {
  await userEvent.setup().click(await screen.findByRole('button', { name }))
  return screen.findByRole('tooltip')
}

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
  expect(marks[0]!.textContent).toBe('已修正')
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
  expect(screen.queryByText(/分數上限/)).not.toBeInTheDocument()
  expect(await openInfo()).toHaveTextContent('圖表畫到 185 分，這不是分數上限。')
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

it('keeps every explanation behind the info icon and the empty state on the page', async () => {
  renderApp(<ExplorationChart view={{ ...make(0), axis_cap: null }} />)
  expect(await screen.findByText('這場對話還整理不出主要論點。')).toBeInTheDocument()
  expect(screen.queryByText(/不是完成率|沒有涵蓋/)).not.toBeInTheDocument()
  const info = await openInfo()
  expect(info).toHaveTextContent('分數表示這場對話已累積的探索成果，不是完成率、立場或人格評分。')
  expect(info).toHaveTextContent('這份成果可能沒有涵蓋整場對話。')
  expect(info).not.toHaveTextContent(/圖表|已修正/)
})

it('explains only what applies to this result', async () => {
  renderApp(<ExplorationChart view={{ ...make(1), status: 'complete' }} />)
  const info = await openInfo()
  expect(info.textContent).toBe('分數表示這場對話已累積的探索成果，不是完成率、立場或人格評分。')
})

it.each([
  ['zh-TW', '說明', '標示「已修正」的論點，是你後來改採其他立場，保留作紀錄。'],
  ['en', 'Info', 'Points marked "Revised" are ones you later replaced with another position; they are kept as a record.'],
  ['es', 'Información', 'Los argumentos marcados como «Revisado» son los que después cambiaste por otra postura; se conservan como registro.'],
] as const)('explains the revised mark to the student only when it appears (%s)', async (lang, name, text) => {
  mockMe(makeMe({ student: true }, { language: lang }))
  const view = make(2)
  view.axes[1]!.status = 'superseded'
  renderApp(<ExplorationChart view={view} />)
  await screen.findByRole('button', { name })
  expect(screen.queryByText(text)).not.toBeInTheDocument()
  expect(await openInfo(name)).toHaveTextContent(text)
})

it('keeps the short label on the radar when the list shows the full claim', async () => {
  const view = make(3)
  Object.assign(view.axes[0]!, { label: '說謊有時對', stance_summary: '我認為說謊有時對。' })
  renderApp(<ExplorationChart view={view} />)
  expect((await screen.findAllByTestId('exploration-axis'))[0]).toHaveTextContent('我認為說謊有時對: 0 / 100')
  expect(screen.getByTestId('exploration-radar').querySelector('text')).toHaveTextContent(/^說謊有時對$/)
})

it('names a line by the student\'s claim when the model wrote an internal identifier as its label', async () => {
  const view = make(3)
  view.axes[0]!.label = 'choice_vs_determinism'
  view.axes[1]!.label = 'moral_responsibility'
  renderApp(<ExplorationChart view={view} />)
  const axes = await screen.findAllByTestId('exploration-axis')
  expect(axes[0]).toHaveTextContent('完整主張0: 0')
  expect(axes[0]!.textContent?.match(/完整主張0/g)).toHaveLength(1)
  expect(axes[1]).toHaveTextContent('完整主張1: 25')
  expect(axes[2]).toHaveTextContent('核心論點2: 25')
  expect(screen.queryByText(/choice|moral/)).not.toBeInTheDocument()
})

it('keeps ordinary labels in English, single words included', async () => {
  const view = make(2)
  view.axes[0]!.label = 'Fairness'
  view.axes[1]!.label = 'self-defense'
  renderApp(<ExplorationChart view={view} />)
  expect(await screen.findByText(/^Fairness: 0/)).toBeInTheDocument()
  expect(screen.getByText(/^self-defense: 25/)).toBeInTheDocument()
})

it('puts the claim, not the identifier, on the radar and drops the full stop from the title', async () => {
  const view = make(3)
  Object.assign(view.axes[0]!, { label: 'choice_vs_determinism', stance_summary: '人的選擇仍然是自由的。' })
  renderApp(<ExplorationChart view={view} />)
  const axes = await screen.findAllByTestId('exploration-axis')
  expect(axes[0]!.textContent).toBe('人的選擇仍然是自由的: 0 / 100')
  const labels = [...screen.getByTestId('exploration-radar').querySelectorAll('text')].map((label) => label.textContent)
  expect(labels).toEqual(['人的選擇仍然是…', '核心論點1', '核心論點2'])
})

it('names a bar by the claim too, for screen readers', async () => {
  const view = make(2)
  view.axes[1]!.label = 'moral_responsibility'
  renderApp(<ExplorationChart view={view} />)
  expect(await screen.findByRole('img', { name: '完整主張1: 25' })).toBeInTheDocument()
  expect(screen.queryByRole('img', { name: /moral/ })).not.toBeInTheDocument()
})
