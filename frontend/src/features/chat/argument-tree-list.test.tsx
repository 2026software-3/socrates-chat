import { fireEvent, render, screen, within } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { MemoryRouter } from 'react-router'
import { describe, expect, it } from 'vitest'
import type { ArgumentNode, ArgumentTree } from '@/features/chat/argument-tree'
import { ArgumentTreeExplorer } from '@/features/chat/argument-tree-explorer'
import { I18nProvider } from '@/i18n'

const relations = {
  claim: null, premise: 'support', rebuttal: 'attack', boundary: 'qualify', precision: 'precision',
  independent_judgment: 'reflect', opposing_proposition: 'context_only',
} as const
function node(kind: ArgumentNode['kind'], label: string, round: number, children: ArgumentNode[] = []): ArgumentNode {
  return {
    id: `TREE-"${label}"`, kind, label, source_round: round, evidence: `原句：${label}`, parent: kind === 'claim' ? null : 'TREE-parent',
    relation: relations[kind], origin: kind === 'opposing_proposition' ? 'assistant_question_scenario' : 'user', children,
  }
}
const treeOf = (root: ArgumentNode, original?: ArgumentNode): ArgumentTree => ({
  topic_id: 'TREE', title: '合成題目', node_count: 1, review_status: 'unreviewed', root,
  ...(original ? {
    original_root: original,
    transitions: [{ from_root: 'TREE-H0', to_root: 'TREE-C0', source_round: 3, label: '改依課程性質決定', evidence: '原句：後來改變' }],
  } : {}),
})
const shifted = treeOf(
  node('claim', '保留部分考試', 3, [
    node('premise', '基礎課需要考試', 3, [node('precision', '例如數學', 4)]),
    node('boundary', '只限基礎課', 4, [node('premise', '應用課看作品', 4)]),
    node('independent_judgment', '比例還沒想好', 5),
    node('opposing_proposition', '如果沒有考試呢', 4),
  ]),
  node('claim', '全面取消考試', 1, [
    node('premise', '考試壓力太大', 1, [node('rebuttal', '壓力也有好處', 2)]),
    node('premise', '作品更準', 2, [node('rebuttal', '作品也會抄', 2)]),
  ]),
)
const show = (tree: ArgumentTree, labelLang: 'zh-TW' | 'en' = 'zh-TW') => {
  const view = render(<I18nProvider initial="zh-TW"><MemoryRouter><ArgumentTreeExplorer tree={tree} labelLang={labelLang} /></MemoryRouter></I18nProvider>)
  const asList = screen.queryByRole('button', { name: '改看清單' })
  if (asList) fireEvent.click(asList)
  return view
}
/** 某個想法自己的卡片，不含下一層。 */
const card = (label: string) => screen.getAllByText(label).map((el) => el.closest('summary')).find(Boolean)!
const lens = (name: string) => userEvent.click(within(screen.getByRole('group', { name: '想看什麼' })).getByRole('button', { name }))
const matched = () => [...document.querySelectorAll('[data-match="true"]')].map((el) => el.querySelector('[data-label]')!.textContent)

describe('argument tree list', () => {
  it('reads from the current claim through the change to the first claim', () => {
    show(shifted)
    const current = screen.getByRole('region', { name: '目前的主張' })
    const original = screen.getByRole('region', { name: '起初的主張' })
    expect(within(current).getByText('保留部分考試')).toBeInTheDocument()
    expect(within(original).getByText('全面取消考試')).toBeInTheDocument()
    expect(current).toAppearBefore(screen.getByText('改依課程性質決定'))
    expect(screen.getByText('改依課程性質決定')).toAppearBefore(original)
  })

  it('nests thoughts and says in words how each one relates to the thought above', () => {
    show(shifted)
    const reason = card('基礎課需要考試')
    expect(reason).toHaveTextContent('理由')
    expect(reason).toHaveTextContent('支持：保留部分考試')
    expect(within(reason.closest('li')!).getByRole('list')).toContainElement(card('例如數學'))
    expect(card('只限基礎課')).toHaveTextContent('限制：保留部分考試')
    expect(card('壓力也有好處')).toHaveTextContent('反駁：考試壓力太大')
    expect(card('比例還沒想好')).toHaveTextContent('還在想')
  })

  it('reveals the quote under the thought that was opened, and only there', async () => {
    show(shifted)
    const quote = screen.getByText('原句：基礎課需要考試')
    expect(quote).not.toBeVisible()
    await userEvent.click(card('基礎課需要考試'))
    expect(quote).toBeVisible()
    expect(quote.closest('details')).toHaveTextContent('你在第 3 回合說')
    expect(screen.getByText('原句：例如數學')).not.toBeVisible()
  })

  it('never presents a scenario by Socrates as something the student said', () => {
    show(shifted)
    const scenario = card('如果沒有考試呢')
    expect(scenario).toHaveTextContent('蘇格拉底的假設')
    expect(scenario.closest('details')).toHaveTextContent('蘇格拉底在第 4 回合問')
    expect(scenario.closest('details')).not.toHaveTextContent('你在第')
  })

  it('notes a later objection, but not one from the same round, and never calls a thought abandoned', () => {
    const { container } = show(shifted)
    expect(card('考試壓力太大')).toHaveTextContent('後來反駁過')
    expect(card('作品更準')).not.toHaveTextContent('後來反駁過')
    expect(container).not.toHaveTextContent('放棄')
  })

  it('says in words that the change leads from the first claim to the current one', () => {
    show(shifted)
    expect(screen.getByText('想法轉變').closest('summary')).toHaveTextContent('從起初的主張轉到目前的主張')
  })

  it('shows only the current claim and its reasons when the position never changed', () => {
    show(treeOf(node('claim', '支持使用工具', 1, [node('premise', '節省時間', 1)])))
    expect(screen.getByRole('region', { name: '目前的主張' })).toBeInTheDocument()
    expect(screen.queryByRole('region', { name: '起初的主張' })).not.toBeInTheDocument()
    expect(screen.queryByText('想法轉變')).not.toBeInTheDocument()
  })

  it('shows a lone claim with one hint instead of an empty tree', () => {
    show(treeOf(node('claim', '支持使用工具', 1)))
    expect(screen.getByText('支持使用工具')).toBeInTheDocument()
    expect(screen.getByText(/只整理出一個主張/)).toBeInTheDocument()
    expect(screen.queryByRole('group', { name: '想看什麼' })).not.toBeInTheDocument()
  })

  it('points out what supports the claim, where thinking changed and what is open, keeping the rest', async () => {
    show(shifted)
    await lens('什麼支撐我的主張')
    expect(matched()).toEqual(['保留部分考試', '基礎課需要考試'])
    expect(screen.getByRole('status')).toHaveTextContent('符合的想法：2')
    expect(screen.getByText('比例還沒想好')).toBeInTheDocument()
    await lens('想法在哪裡改變')
    expect(matched()).toEqual(['保留部分考試', '改依課程性質決定', '全面取消考試', '考試壓力太大', '壓力也有好處', '作品也會抄'])
    await lens('還沒想清楚的')
    expect(matched()).toEqual(['比例還沒想好'])
    await lens('全部')
    expect(matched()).toEqual([])
    expect(screen.getByRole('status')).toBeEmptyDOMElement()
  })

  it('follows support through a subordinate claim, but not past an objection', async () => {
    const claim: ArgumentNode = { ...node('claim', '所以工具應該開放', 2, [node('premise', '大家都用得到', 2)]), parent: 'TREE-parent', relation: 'support' }
    show(treeOf(node('claim', '支持使用工具', 1, [claim, node('rebuttal', '可能會依賴', 2, [node('premise', '同學已經依賴', 2)])])))
    await lens('什麼支撐我的主張')
    expect(matched()).toEqual(['支持使用工具', '所以工具應該開放', '大家都用得到'])
    expect(screen.getByRole('status')).toHaveTextContent('符合的想法：3')
  })

  it('says so when nothing fits what the student wants to look at', async () => {
    show(treeOf(node('claim', '支持使用工具', 1, [node('premise', '節省時間', 1)])))
    await lens('還沒想清楚的')
    expect(screen.getByRole('status')).toHaveTextContent('這場對話沒有符合的想法。')
  })

  it('folds deeper thoughts of a very large tree and opens them on request or when they fit the view', async () => {
    const many = Array.from({ length: 13 }, (_, i) => node('premise', `理由 ${i}`, 1, [node(i ? 'precision' : 'independent_judgment', `細節 ${i}`, 2)]))
    show(treeOf(node('claim', '支持使用工具', 1, many)))
    expect(screen.queryByText('細節 1')).not.toBeInTheDocument()
    const more = within(card('理由 1').closest('li')!).getByRole('button', { name: '相關的想法（1）' })
    expect(more).toHaveAttribute('aria-expanded', 'false')
    await userEvent.click(more)
    expect(screen.getByText('細節 1')).toBeInTheDocument()
    expect(more).toHaveFocus()
    expect(screen.queryByText('細節 0')).not.toBeInTheDocument()
    await lens('還沒想清楚的')
    expect(screen.getByText('細節 0')).toBeInTheDocument()
  })

  it('shows long and unsafe text as written, in the language it was written in', () => {
    const long = '<img src=x onerror=alert(1)>' + '很長的想法'.repeat(60)
    const { container } = show(treeOf(node('claim', long, 1, [node('premise', 'saves time', 1)])), 'en')
    expect(container.querySelector('img')).toBeNull()
    expect(screen.getAllByText(long)[0]).toHaveAttribute('lang', 'en')
  })
})
