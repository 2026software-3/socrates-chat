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

it('describes autonomous model termination without claiming the old closing rules were used', async () => {
  renderApp(<ExplorationChart view={{ ...make(3), termination_reason: 'MODEL_THRESHOLD_TOPIC_FINISHED' }} />)
  expect(await screen.findByText(/依探索模型自主收尾/)).toBeInTheDocument()
})

it('shows uncapped axis evidence above 100 without a percentage denominator or clipping', async () => {
  mockMe(makeMe({ student: true }))
  const view = make(1)
  view.axes[0]!.score = 185
  renderApp(<ExplorationChart view={{ ...view, axis_cap: null }} />)
  expect(await screen.findByText('核心論點0: 185')).toBeInTheDocument()
  expect(screen.getAllByTestId('exploration-axis')).toHaveLength(1)
  expect(screen.queryByText(/185 \/ 100/)).not.toBeInTheDocument()
  expect(screen.getByText(/不是得分上限/)).toBeInTheDocument()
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
