import { act, render, screen, within } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { MemoryRouter } from 'react-router'
import { afterEach, describe, expect, it, vi } from 'vitest'
import type { ArgumentNode, ArgumentTree } from '@/features/chat/argument-tree'
import { ArgumentTreeExplorer } from '@/features/chat/argument-tree-explorer'
import * as oliveScene from '@/features/chat/olive-scene'
import { I18nProvider } from '@/i18n'

const relations = { claim: null, premise: 'support', rebuttal: 'attack', boundary: 'qualify', precision: 'precision', independent_judgment: 'reflect', opposing_proposition: 'context_only' } as const
const node = (kind: ArgumentNode['kind'], label: string, round: number, children: ArgumentNode[] = []): ArgumentNode => ({
  id: `TREE-"${label}"`, kind, label, source_round: round, evidence: `原句：${label}`, parent: kind === 'claim' ? null : 'TREE-x',
  relation: relations[kind], origin: kind === 'opposing_proposition' ? 'assistant_question_scenario' : 'user', children,
})
const shifted: ArgumentTree = {
  topic_id: 'TREE', title: '合成題目', node_count: 8, review_status: 'unreviewed',
  root: node('claim', '保留部分考試', 3, [
    node('premise', '基礎課需要考試', 3, [node('precision', '例如數學', 4), node('independent_judgment', '體育不確定', 4)]),
    node('independent_judgment', '比例還沒想好', 5),
  ]),
  original_root: node('claim', '全面取消考試', 1, [node('premise', '考試壓力太大', 1)]),
  transitions: [{ from_root: 'a', to_root: 'b', source_round: 3, label: '改依課程性質決定', evidence: '原句：後來改變' }],
}
const show = (tree = shifted) => render(<I18nProvider initial="zh-TW"><MemoryRouter><ArgumentTreeExplorer tree={tree} labelLang="zh-TW" /></MemoryRouter></I18nProvider>)
const card = (label: string) => screen.queryAllByRole('button').find((button) => button.querySelector('[data-label]')?.textContent === label)
const lens = async (name: string) => userEvent.click(within(screen.getByRole('group', { name: '想看什麼' })).getByRole('button', { name }))

afterEach(() => { vi.unstubAllGlobals(); vi.restoreAllMocks() })

describe('argument tree camera', () => {
  it('starts at the current claim with its first level, and says where more can grow', () => {
    show()
    expect(card('保留部分考試')).toHaveAttribute('aria-expanded', 'false')
    expect(card('基礎課需要考試')).toHaveTextContent('再長出 2 個')
    expect(card('比例還沒想好')).not.toHaveTextContent('再長出')
    expect(card('例如數學')).toBeUndefined()
    expect(card('全面取消考試')).toHaveTextContent('再長出 1 個')
  })

  it('grows the next level, shows the quote and announces how many thoughts appeared', async () => {
    show()
    await userEvent.click(card('基礎課需要考試')!)
    expect(card('基礎課需要考試')).toHaveAttribute('aria-expanded', 'true')
    expect(card('基礎課需要考試')).toHaveFocus()
    expect(screen.getByText('原句：基礎課需要考試')).toBeInTheDocument()
    expect(screen.getByText('你在第 3 回合說')).toBeInTheDocument()
    expect(card('例如數學')).toHaveTextContent('補充說明：基礎課需要考試')
    expect(card('比例還沒想好')).toBeUndefined()
    expect(card('保留部分考試')).toHaveTextContent('旁邊還有 1 個')
    expect(screen.getByRole('status')).toHaveTextContent('長出 2 個想法')
    await userEvent.click(card('例如數學')!)
    expect(screen.getByRole('status')).toHaveTextContent('這個想法到這裡為止。')
  })

  it('draws the tree once per step, after the new cards are measured', async () => {
    const build = vi.spyOn(oliveScene, 'buildScene')
    show()
    build.mockClear()
    await userEvent.click(card('基礎課需要考試')!)
    expect(card('例如數學')).toBeDefined()
    expect(build).toHaveBeenCalledTimes(1)
    build.mockRestore()
  })

  it('goes back one level with the button or Escape and keeps focus on the thought', async () => {
    show()
    await userEvent.click(card('基礎課需要考試')!)
    await userEvent.click(card('例如數學')!)
    await userEvent.keyboard('{Escape}')
    expect(card('基礎課需要考試')).toHaveFocus()
    expect(screen.getByText('原句：基礎課需要考試')).toBeInTheDocument()
    await userEvent.click(screen.getByRole('button', { name: '回到目前的主張' }))
    expect(card('保留部分考試')).toHaveFocus()
    expect(card('比例還沒想好')).toBeDefined()
  })

  it('closes the quote when the same thought is chosen again', async () => {
    show()
    await userEvent.click(card('保留部分考試')!)
    expect(screen.getByText('原句：保留部分考試')).toBeInTheDocument()
    await userEvent.click(card('保留部分考試')!)
    expect(screen.queryByText('原句：保留部分考試')).not.toBeInTheDocument()
  })

  it('leads down to the first claim and its roots', async () => {
    show()
    await userEvent.click(screen.getByRole('button', { name: '看起初的主張' }))
    expect(card('全面取消考試')).toHaveFocus()
    expect(card('考試壓力太大')).toBeDefined()
    await userEvent.click(card('改依課程性質決定')!)
    expect(screen.getByText('原句：後來改變')).toBeInTheDocument()
    await userEvent.click(screen.getByRole('button', { name: '回到目前的主張' }))
    expect(card('保留部分考試')).toHaveFocus()
  })

  it('visits matching thoughts one by one, wherever they are', async () => {
    show()
    await lens('還沒想清楚的')
    const tour = screen.getByRole('group', { name: '符合的想法' })
    expect(tour).toHaveTextContent('1／2')
    expect(screen.getByText('原句：體育不確定')).toBeInTheDocument()
    const next = within(tour).getByRole('button', { name: '下一個' })
    await userEvent.click(next)
    expect(tour).toHaveTextContent('2／2')
    expect(screen.getByText('原句：比例還沒想好')).toBeInTheDocument()
    expect(next).toHaveFocus()
    await userEvent.click(next)
    expect(tour).toHaveTextContent('1／2')
    await lens('全部')
    expect(screen.queryByRole('group', { name: '符合的想法' })).not.toBeInTheDocument()
    expect(card('保留部分考試')).toHaveAttribute('aria-expanded', 'false')
  })

  it('stays where it is and says so when nothing fits', async () => {
    show({ ...shifted, root: node('claim', '支持使用工具', 1, [node('premise', '節省時間', 1)]), original_root: undefined, transitions: undefined })
    await lens('還沒想清楚的')
    expect(screen.getByText('這場對話沒有符合的想法。')).toBeInTheDocument()
    expect(card('節省時間')).toBeDefined()
    expect(screen.queryByRole('button', { name: '看起初的主張' })).not.toBeInTheDocument()
  })

  it('switches to the list and back without losing the place or the question', async () => {
    show()
    await userEvent.click(card('基礎課需要考試')!)
    await userEvent.click(screen.getByRole('button', { name: '改看清單' }))
    expect(screen.getByRole('region', { name: '起初的主張' })).toBeInTheDocument()
    expect(screen.getByText('考試壓力太大')).toBeInTheDocument()
    await userEvent.click(screen.getByRole('button', { name: '改看樹' }))
    expect(card('基礎課需要考試')).toHaveAttribute('aria-expanded', 'true')
  })

  it('offers the questions as one menu on a phone', async () => {
    vi.stubGlobal('matchMedia', (query: string) => ({ matches: query.includes('max-width'), addEventListener() {}, removeEventListener() {} }))
    show()
    expect(screen.getByRole('combobox', { name: '想看什麼' })).toBeInTheDocument()
    expect(screen.queryByRole('group', { name: '想看什麼' })).not.toBeInTheDocument()
    // 標籤只給輔助技術讀，把高度留給樹
    expect(screen.getByText('想看什麼')).toHaveClass('sr-only')
  })

  it('marks a scenario by Socrates as not the student’s words', async () => {
    show({ ...shifted, root: node('claim', '支持', 1, [node('opposing_proposition', '如果人人都用呢', 2)]) })
    await userEvent.click(card('如果人人都用呢')!)
    expect(card('如果人人都用呢')).toHaveTextContent('蘇格拉底的假設')
    expect(screen.getByText('蘇格拉底在第 2 回合問')).toBeInTheDocument()
  })
})

describe('the whole argument tree', () => {
  let width = 1100
  let resize: (() => void)[] = []
  const wide = () => {
    width = 1100
    resize = []
    vi.spyOn(HTMLElement.prototype, 'clientWidth', 'get').mockImplementation(() => width)
    vi.stubGlobal('ResizeObserver', class { constructor(update: () => void) { resize.push(update) } observe() {} disconnect() {} })
    show()
  }
  const setWidth = (next: number) => act(() => { width = next; for (const update of [...resize]) update() })

  it('shows every thought at once, named with what it answers', () => {
    wide()
    for (const label of ['保留部分考試', '例如數學', '體育不確定', '比例還沒想好', '改依課程性質決定', '全面取消考試', '考試壓力太大']) expect(card(label)).toBeDefined()
    expect(card('例如數學')).toHaveTextContent('補充說明：基礎課需要考試')
    expect(card('基礎課需要考試')).not.toHaveTextContent('再長出')
    expect(screen.queryByRole('button', { name: '看起初的主張' })).not.toBeInTheDocument()
  })

  it('keeps the quote at the bottom, and Escape returns to the thought', async () => {
    wide()
    card('例如數學')!.focus()
    await userEvent.keyboard('{Enter}')
    const quote = screen.getByRole('region', { name: '你在第 4 回合說' })
    expect(quote).toHaveTextContent('原句：例如數學')
    expect(quote).toHaveFocus()
    expect(card('例如數學')).toHaveAttribute('aria-expanded', 'true')
    await userEvent.keyboard('{Escape}')
    expect(quote).not.toBeInTheDocument()
    expect(card('例如數學')).toHaveFocus()
  })

  it('leaves focus on the thought when it is clicked, and closes from the panel', async () => {
    wide()
    await userEvent.click(card('改依課程性質決定')!)
    expect(card('改依課程性質決定')).toHaveFocus()
    expect(screen.getByText('原句：後來改變')).toBeInTheDocument()
    await userEvent.click(screen.getByRole('button', { name: '關閉' }))
    expect(screen.queryByText('原句：後來改變')).not.toBeInTheDocument()
    expect(card('改依課程性質決定')).toHaveFocus()
  })

  it('points out matching thoughts without moving or opening anything', async () => {
    wide()
    await lens('還沒想清楚的')
    expect(screen.getByRole('status')).toHaveTextContent('符合的想法：2')
    expect(card('體育不確定')).toHaveAttribute('data-match', 'true')
    expect(card('例如數學')).toHaveAttribute('data-match', 'false')
    expect(screen.queryByText('原句：體育不確定')).not.toBeInTheDocument()
    expect(screen.queryByRole('group', { name: '符合的想法' })).not.toBeInTheDocument()
  })

  it('changes to the camera when the window gets narrow, keeping the thought, the quote and focus', async () => {
    wide()
    await userEvent.click(card('基礎課需要考試')!)
    setWidth(700)
    expect(card('基礎課需要考試')).toHaveAttribute('aria-expanded', 'true')
    expect(card('基礎課需要考試')).toHaveFocus()
    expect(card('比例還沒想好')).toBeUndefined()
    setWidth(1100)
    expect(card('比例還沒想好')).toBeDefined()
    expect(card('基礎課需要考試')).toHaveFocus()
    expect(screen.getByText('原句：基礎課需要考試')).toBeInTheDocument()
  })
})
