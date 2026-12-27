import { screen, within } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { http, HttpResponse } from 'msw'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import bronzeRoad from '@/assets/achievement-badges/dialogue_path-1.svg?no-inline'
import silverRoad from '@/assets/achievement-badges/dialogue_path-2.svg?no-inline'
import lockedGoldRoad from '@/assets/achievement-badges/locked/dialogue_path-3.svg?no-inline'
import lockedOwl from '@/assets/achievement-badges/locked/sharp_reasoner-1.svg?no-inline'
import type { Lang } from '@/i18n/define'
import { makeMe, mockMe, renderApp } from '@/test/render'
import { server } from '@/test/server'
import { ACHIEVEMENTS } from '@/test/student-achievements-data'

const serve = (items: unknown[]) => server.use(http.get('/api/achievements', () => HttpResponse.json(items)))
const failure = () => HttpResponse.json({ error: { code: 'internal', request_id: 'achievements-test' } }, { status: 500 })

async function openAchievements(lang: Lang = 'zh-TW', tab = '成就') {
  mockMe(makeMe({ student: true }, { language: lang }))
  renderApp(null, { route: '/tasks', lang })
  await userEvent.click(await screen.findByRole('tab', { name: tab }))
  return screen.getByRole('tabpanel')
}
const card = async (name: string) => (await screen.findByRole('heading', { name })).closest('article')!
const pictures = (element: HTMLElement) => [...element.querySelectorAll('img')].map((image) => image.getAttribute('src'))
async function openDetails(name: string) {
  await userEvent.click(await screen.findByRole('button', { name }))
  return screen.findByRole('dialog', { name })
}

describe('achievements', () => {
  beforeEach(() => {
    // The unlock effect has its own tests; here the result shows directly.
    vi.stubGlobal('matchMedia', (query: string) => ({ matches: true, media: query, addEventListener: () => {}, removeEventListener: () => {} }))
    server.use(
      http.get('/api/tasks', () => HttpResponse.json([])),
      http.get('/api/points', () => HttpResponse.json({ balance: 128 })),
    )
  })

  afterEach(() => { vi.unstubAllGlobals() })

  it('shows every achievement and counts the unlocked badges', async () => {
    serve(ACHIEVEMENTS)
    const panel = await openAchievements()

    expect(await within(panel).findAllByRole('article')).toHaveLength(12)
    expect(within(panel).getByText('10/20')).toBeInTheDocument()
    const meter = within(panel).getByRole('progressbar', { name: '已解鎖徽章' })
    expect(meter).toHaveAttribute('value', '10')
    expect(meter).toHaveAttribute('max', '20')
  })

  it('tells an unlocked achievement from a locked one in words and shows the progress of the locked one', async () => {
    serve(ACHIEVEMENTS)
    await openAchievements()

    const unlocked = await card('初試問答')
    expect(within(unlocked).getByText('已解鎖')).toBeInTheDocument()
    expect(unlocked).not.toHaveTextContent('/')

    const locked = await card('思辨高手')
    expect(within(locked).getByText('未解鎖・4/5')).toBeInTheDocument()
    expect(pictures(locked)).toEqual([lockedOwl])
    expect(locked.querySelector('img')).toHaveAttribute('alt', '')
  })

  it('puts the highest unlocked badge in front of the other levels', async () => {
    serve(ACHIEVEMENTS)
    await openAchievements()

    const path = await card('思辨之路')
    expect(path.querySelector('[data-place="front"]')).toHaveAttribute('src', silverRoad)
    expect(path.querySelector('[data-place="left"]')).toHaveAttribute('src', bronzeRoad)
    expect(path.querySelector('[data-place="right"]')).toHaveAttribute('src', lockedGoldRoad)
    expect(path).toHaveTextContent('已解鎖：銀・23/50')

    expect(await card('任務達人')).toHaveTextContent('已解鎖：金')
    expect(await card('任務達人')).not.toHaveTextContent('/')
    expect(await card('造型收藏家')).toHaveTextContent('未解鎖・1/3')
  })

  it('opens the condition and every level, with points only for what can still be earned', async () => {
    serve(ACHIEVEMENTS)
    await openAchievements()

    const dialog = await openDetails('思辨之路')
    expect(dialog).toHaveTextContent('累積完成 50 場對話')
    const [bronze, silver, gold] = within(dialog).getAllByRole('listitem')
    expect(bronze).toHaveTextContent('銅 5已解鎖・2026 年 11 月 1 日')
    expect(silver).toHaveTextContent('銀 20已解鎖・2026 年 11 月 1 日')
    expect(silver).not.toHaveTextContent('點數')
    expect(gold).toHaveTextContent('金 50未解鎖・進度 23/50 場+ 10 點數')

    await userEvent.click(within(dialog).getByRole('button', { name: '關閉' }))
    expect(screen.queryByRole('dialog')).not.toBeInTheDocument()
    expect(screen.getByRole('button', { name: '思辨之路' })).toHaveFocus()
  })

  it('opens with the keyboard and closes with Escape', async () => {
    serve(ACHIEVEMENTS)
    await openAchievements()

    ;(await screen.findByRole('button', { name: '思辨高手' })).focus()
    await userEvent.keyboard('{Enter}')
    const dialog = await screen.findByRole('dialog', { name: '思辨高手' })
    expect(within(dialog).getAllByRole('listitem')).toHaveLength(1)
    expect(dialog).toHaveTextContent('未解鎖・進度 4/5 分')
    await userEvent.keyboard('{Escape}')
    expect(screen.queryByRole('dialog')).not.toBeInTheDocument()
  })

  it('never shows more progress than the threshold of a level that is still locked', async () => {
    serve([{ ...ACHIEVEMENTS[7]!, progress: 140 }])
    await openAchievements()

    expect(await card('百場思辨')).toHaveTextContent('未解鎖・100/100')
  })

  it('shows only the unlocked level of a disabled achievement', async () => {
    const path = ACHIEVEMENTS[1]!
    serve([{ ...path, enabled: false, levels: path.levels.slice(0, 1) }])
    const panel = await openAchievements()

    const disabled = await card('思辨之路')
    expect(disabled).toHaveTextContent('已解鎖：銅')
    expect(disabled).not.toHaveTextContent('/')
    expect(pictures(disabled)).toHaveLength(1)
    expect(within(panel).getByText('1/1')).toBeInTheDocument()
    expect(within(await openDetails('思辨之路')).getAllByRole('listitem')).toHaveLength(1)
  })

  it('falls back to a trophy for an achievement and a condition it does not know', async () => {
    const base = ACHIEVEMENTS[7]!
    const level = base.levels[0]!
    serve([{
      ...base, id: 'new_insight', condition_type: 'something_new', progress: 2,
      name: { zh_tw: '新的洞見', en: 'New Insight', es: 'Nueva idea' },
      levels: [1, 2, 3, 4].map((n) => ({ ...level, level: n, threshold: n * 3 })),
    }])
    await openAchievements()

    const unknown = await card('新的洞見')
    expect(pictures(unknown)).toEqual([])
    expect(unknown).toHaveTextContent('未解鎖・2/3')
    const dialog = await openDetails('新的洞見')
    expect(within(dialog).getAllByRole('listitem').at(-1)).toHaveTextContent('第 4 級 12')
  })

  it('follows the language of the student', async () => {
    serve(ACHIEVEMENTS)
    await openAchievements('en', 'Achievements')

    const path = await card('Path of Inquiry')
    expect(path).toHaveTextContent('Unlocked: Silver · 23/50')
    const dialog = await openDetails('Path of Inquiry')
    expect(dialog).toHaveTextContent('Complete 50 dialogues in total')
    expect(dialog).toHaveTextContent('Locked · Progress 23/50 dialogues')
  })

  it('announces loading, then recovers from an error to the empty state', async () => {
    server.use(http.get('/api/achievements', failure))
    const panel = await openAchievements()

    const alert = await within(panel).findByRole('alert')
    expect(alert).toHaveTextContent('achievements-test')
    serve([])
    await userEvent.click(within(alert).getByRole('button', { name: '重試' }))
    expect(await within(panel).findByText('目前沒有成就。')).toBeInTheDocument()
    expect(within(panel).queryByRole('alert')).not.toBeInTheDocument()
    expect(within(panel).queryByRole('progressbar')).not.toBeInTheDocument()
  })
})
