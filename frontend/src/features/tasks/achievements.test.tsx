import { screen, within } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { http, HttpResponse } from 'msw'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import silverRoad from '@/assets/achievement-badges/dialogue_path-2.svg?no-inline'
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
const picture = (element: HTMLElement) => element.querySelector(':scope > img')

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
    expect(unlocked).toHaveTextContent('完成你的第一場對話')
    expect(unlocked).toHaveTextContent('+ 10 點數')
    expect(within(unlocked).getByText('已解鎖')).toBeInTheDocument()
    expect(unlocked).not.toHaveTextContent('進度')

    const locked = await card('思辨高手')
    expect(within(locked).getByText('未解鎖')).toBeInTheDocument()
    expect(locked).toHaveTextContent('進度 4/5 分')
    expect(picture(locked)).toHaveAttribute('src', lockedOwl)
    expect(picture(locked)).toHaveAttribute('alt', '')
  })

  it('shows the levels, the highest unlocked badge and what the next level needs', async () => {
    serve(ACHIEVEMENTS)
    await openAchievements()

    const path = await card('思辨之路')
    expect(picture(path)).toHaveAttribute('src', silverRoad)
    expect(within(path).getByText('已解鎖・銀')).toBeInTheDocument()
    expect(path).toHaveTextContent('累積完成 50 場對話')
    expect(path).toHaveTextContent('下一級 23/50 場')
    expect(within(path).getAllByRole('listitem').map((item) => item.textContent)).toEqual(['銅 5已解鎖', '銀 20已解鎖', '金 50未解鎖'])

    const complete = await card('任務達人')
    expect(within(complete).getByText('已解鎖・金')).toBeInTheDocument()
    expect(complete).not.toHaveTextContent('下一級')
    expect(await card('造型收藏家')).toHaveTextContent('進度 1/3 件')
  })

  it('never shows more progress than the threshold of a level that is still locked', async () => {
    serve([{ ...ACHIEVEMENTS[7]!, progress: 140 }])
    await openAchievements()

    expect(await card('百場思辨')).toHaveTextContent('進度 100/100 場')
  })

  it('shows only the unlocked level of a disabled achievement', async () => {
    const path = ACHIEVEMENTS[1]!
    serve([{ ...path, enabled: false, levels: path.levels.slice(0, 1) }])
    const panel = await openAchievements()

    const disabled = await card('思辨之路')
    expect(within(disabled).getByText('已解鎖・銅')).toBeInTheDocument()
    expect(within(disabled).getAllByRole('listitem')).toHaveLength(1)
    expect(disabled).not.toHaveTextContent('下一級')
    expect(within(panel).getByText('1/1')).toBeInTheDocument()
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
    expect(unknown.querySelector('img')).not.toBeInTheDocument()
    expect(unknown).toHaveTextContent('進度 2/3')
    expect(within(unknown).getAllByRole('listitem').at(-1)).toHaveTextContent('第 4 級 12')
  })

  it('follows the language of the student', async () => {
    serve(ACHIEVEMENTS)
    await openAchievements('en', 'Achievements')

    const path = await card('Path of Inquiry')
    expect(path).toHaveTextContent('Complete 50 dialogues in total')
    expect(path).toHaveTextContent('Unlocked · Silver')
    expect(path).toHaveTextContent('Next level 23/50 dialogues')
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
