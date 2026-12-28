import { screen, waitFor, within } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { http, HttpResponse } from 'msw'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { makeConversation, makeDetail } from '@/features/chat/test-data'
import type { Me } from '@/lib/types'
import { apiError, makeMe, mockMe, pageOf, renderApp } from '@/test/render'
import { onboardingHandlers } from '@/test/onboarding-handlers'
import { server } from '@/test/server'

const SCENARIO = 'socrates:e2e-onboarding'
const STEP_1 = '先選一間教室'
const STEP_2 = '選一題開始'
const STEP_3 = '說出你的第一個想法'
const student = makeMe({ student: true })

/** 合成資料的截止日都在 2026-11；固定時間，活動才會是開放中。 */
beforeEach(() => {
  vi.useFakeTimers({ toFake: ['Date'], now: new Date('2026-11-02T01:00:00Z') })
  sessionStorage.setItem(SCENARIO, 'first')
  server.use(...onboardingHandlers)
})
afterEach(() => { vi.useRealTimers() })

function open(route = '/', me: Me = student, lang: 'zh-TW' | 'en' | 'es' = 'zh-TW') {
  mockMe({ ...me, language: lang })
  return renderApp(null, { route, lang })
}

const card = (name: string) => screen.findByRole('dialog', { name })
const noCard = () => expect(screen.queryByRole('dialog')).not.toBeInTheDocument()

/** 等「有沒有對話」查完，才能確定指引不會再出現。 */
function countChecks(respond: (archived: boolean) => Response) {
  const seen: boolean[] = []
  server.use(http.get('/api/conversations', ({ request }) => {
    const archived = new URL(request.url).searchParams.get('archived') === 'true'
    seen.push(archived)
    return respond(archived)
  }))
  return seen
}

describe('when the first-use guide starts', () => {
  it('points at the classrooms, takes focus and makes the shell inert', async () => {
    open()
    const dialog = await card(STEP_1)
    expect(dialog).toHaveFocus()
    expect(dialog).not.toHaveAttribute('aria-modal')
    expect(dialog).toHaveAccessibleDescription('老師開的討論都在教室裡。之後也可以到「個人練習」自己找題目。')
    expect(within(dialog).getByText('第 1 步，共 3 步')).toBeInTheDocument()
    expect(within(dialog).queryByRole('button', { name: '上一步' })).not.toBeInTheDocument()
    for (const part of [document.querySelector('header'), document.querySelector('footer')]) expect(part).toHaveAttribute('inert')
    expect(screen.getByRole('link', { name: '進入教室：哲學入門 A 班' }).closest('[inert]')).toBeNull()
  })

  it('waits for the classroom list', async () => {
    let release = () => {}
    const held = new Promise<void>((resolve) => { release = resolve })
    server.use(http.get('/api/catalog', async () => { await held }))
    const checks = countChecks(() => pageOf([]))
    open()
    await waitFor(() => expect(checks).toHaveLength(2))
    noCard()
    release()
    await card(STEP_1)
  })

  it('stays away when the list fails, and starts after a successful retry', async () => {
    sessionStorage.setItem(SCENARIO, 'error')
    const checks = countChecks(() => pageOf([]))
    open()
    const retry = await screen.findByRole('button', { name: '重試' })
    await waitFor(() => expect(checks).toHaveLength(2))
    noCard()
    sessionStorage.setItem(SCENARIO, 'first')
    await userEvent.click(retry)
    await card(STEP_1)
  })

  it.each([
    ['an active conversation', (archived: boolean) => pageOf(archived ? [] : [makeConversation()])],
    ['only an archived conversation', (archived: boolean) => pageOf(archived ? [makeConversation({ is_archived: true })] : [])],
    ['a failed lookup', () => apiError(500, 'internal')],
  ])('does not start with %s', async (_, respond) => {
    const checks = countChecks(respond)
    open()
    await screen.findByRole('list', { name: '目前有可選活動的教室' })
    await waitFor(() => expect(checks).toHaveLength(2))
    noCard()
  })

  it('does not start on a deep link, but does on the next visit to the home page', async () => {
    const checks = countChecks(() => pageOf([]))
    open('/practice')
    await screen.findByRole('button', { name: '開始練習：勇氣是一種知識嗎？' })
    noCard()
    expect(checks).toEqual([])
    await userEvent.click(within(screen.getByRole('navigation', { name: '主導覽' })).getByRole('link', { name: /我的教室/ }))
    await card(STEP_1)
  })

  it.each([
    ['teacher', makeMe({ student: true, teacher: true })],
    ['admin', makeMe({ student: true, admin: true })],
  ])('does not start for a student who is also a %s, who can still open it from the footer', async (_, me) => {
    const checks = countChecks(() => pageOf([]))
    open('/', me)
    await screen.findByRole('list', { name: '目前有可選活動的教室' })
    expect(checks).toEqual([])
    noCard()
    await userEvent.click(screen.getByRole('button', { name: '使用說明' }))
    await card(STEP_1)
  })

  it.each([
    ['not enrolled', makeMe(), '尚未開通'],
    ['changing a temporary password', makeMe({ student: true }, { must_change_password: true }), '更改密碼'],
  ])('leaves the gate alone for an account that is %s', async (_, me, heading) => {
    const checks = countChecks(() => pageOf([]))
    open('/', me)
    await screen.findByRole('heading', { name: heading })
    noCard()
    expect(checks).toEqual([])
    expect(localStorage.getItem(`onboarding-skipped:${me.id}`)).toBeNull()
  })
})

describe('walking through the guide', () => {
  it('goes from a classroom to a topic to the first thought, and never starts a conversation by itself', async () => {
    const posted = vi.fn()
    server.events.on('request:start', ({ request }) => { if (request.method === 'POST') posted(new URL(request.url).pathname) })
    open()
    await userEvent.click(within(await card(STEP_1)).getByRole('button', { name: '下一步' }))

    const second = await card(STEP_2)
    expect(second).toHaveFocus()
    expect(within(second).getByText('第 2 步，共 3 步')).toBeInTheDocument()
    expect(within(second).queryByRole('button', { name: '下一步' })).not.toBeInTheDocument()
    expect(posted).not.toHaveBeenCalled()
    const next = screen.getByRole('region', { name: '下一步' })
    await userEvent.click(within(next).getByRole('button', { name: '開始討論：說謊有時候是對的嗎？' }))

    const third = await card(STEP_3)
    expect(posted).toHaveBeenCalledWith('/api/conversations')
    expect(within(third).queryByRole('button', { name: '略過' })).not.toBeInTheDocument()
    expect(within(third).queryByRole('button', { name: '上一步' })).not.toBeInTheDocument()
    await userEvent.click(within(third).getByRole('button', { name: '完成' }))
    noCard()
    expect(screen.getByRole('textbox')).toHaveFocus()
    expect(document.querySelector('[inert][data-guide-shell]')).toBeNull()
    server.events.removeAllListeners('request:start')
  })

  async function reachThirdStep() {
    open()
    await userEvent.click(within(await card(STEP_1)).getByRole('button', { name: '下一步' }))
    await card(STEP_2)
    await userEvent.click(within(screen.getByRole('region', { name: '下一步' })).getByRole('button'))
    return card(STEP_3)
  }

  it('counts typing as finishing the last step', async () => {
    await reachThirdStep()
    await userEvent.type(screen.getByRole('textbox'), '我')
    noCard()
    expect(screen.getByRole('textbox')).toHaveValue('我')
    expect(screen.queryByText('想再看一次，按頁尾的「使用說明」。')).not.toBeInTheDocument()
  })

  it('treats Escape on the last step as done, not skipped', async () => {
    await reachThirdStep()
    await userEvent.keyboard('{Escape}')
    noCard()
    expect(screen.getByRole('textbox')).toHaveFocus()
    expect(localStorage.getItem(`onboarding-skipped:${student.id}`)).toBeNull()
  })

  it('goes back from the topic to the classrooms', async () => {
    open()
    await userEvent.click(within(await card(STEP_1)).getByRole('button', { name: '下一步' }))
    await userEvent.click(within(await card(STEP_2)).getByRole('button', { name: '上一步' }))
    await card(STEP_1)
  })

  it('follows the student into the topic page and points at its start button', async () => {
    open()
    await userEvent.click(await screen.findByRole('link', { name: '進入教室：哲學入門 A 班' }))
    await card(STEP_2)
    server.use(http.get('/api/catalog/activities/:id/topics/:topicId/books', () => HttpResponse.json([])))
    await userEvent.click(screen.getByRole('link', { name: '說謊有時候是對的嗎？' }))
    const start = await screen.findByRole('button', { name: '開始討論' })
    await card(STEP_2)
    expect(start).toHaveAttribute('data-guide', 'topic')
  })

  it('keeps Tab between the card and the highlighted targets', async () => {
    open()
    const dialog = await card(STEP_1)
    const stops = [
      within(dialog).getByRole('button', { name: '略過' }),
      within(dialog).getByRole('button', { name: '下一步' }),
      ...screen.getAllByRole('link', { name: /^進入教室/ }),
    ]
    for (const stop of [...stops, stops[0]!]) {
      await userEvent.tab()
      expect(stop).toHaveFocus()
    }
    await userEvent.tab({ shift: true })
    expect(stops.at(-1)).toHaveFocus()
  })

  it('takes the overlay away while a conversation is being created and when that fails', async () => {
    server.use(http.post('/api/conversations', () => apiError(500, 'internal')))
    open()
    await userEvent.click(within(await card(STEP_1)).getByRole('button', { name: '下一步' }))
    await card(STEP_2)
    await userEvent.click(within(screen.getByRole('region', { name: '下一步' })).getByRole('button'))
    expect(await screen.findByText('系統發生錯誤，請稍後再試。')).toBeInTheDocument()
    noCard()
    expect(document.querySelector('[inert][data-guide-shell]')).toBeNull()
  })
})

describe('alternatives', () => {
  it('points at personal practice when there is no classroom to choose', async () => {
    sessionStorage.setItem(SCENARIO, 'no-classroom')
    open()
    const dialog = await card('先從個人練習開始')
    await userEvent.click(within(dialog).getByRole('button', { name: '下一步' }))
    await card(STEP_2)
    await userEvent.click(screen.getByRole('button', { name: '開始練習：說謊有時候是對的嗎？' }))
    await card(STEP_3)
  })

  it('explains a classroom with nothing open and leads to personal practice', async () => {
    sessionStorage.setItem(SCENARIO, 'closed')
    open()
    await userEvent.click(within(await card(STEP_1)).getByRole('button', { name: '下一步' }))
    const dialog = await card('這間教室目前沒有能開始的題目')
    expect(within(dialog).getByRole('button', { name: '上一步' })).toBeInTheDocument()
    await userEvent.click(within(dialog).getByRole('button', { name: '下一步' }))
    await screen.findByRole('heading', { level: 1, name: '個人練習' })
    await card(STEP_2)
  })

  it('does not appear when the topic bank is empty too', async () => {
    sessionStorage.setItem(SCENARIO, 'bare')
    const checks = countChecks(() => pageOf([]))
    open()
    await screen.findByRole('heading', { name: '目前沒有可選活動的教室。' })
    await waitFor(() => expect(checks).toHaveLength(2))
    noCard()
  })
})

describe('skipping and replaying', () => {
  it.each([
    ['the button', () => userEvent.click(screen.getByRole('button', { name: '略過' }))],
    ['Escape', () => userEvent.keyboard('{Escape}')],
  ])('skips with %s, returns focus to the highlighted action and remembers this account only', async (_, skip) => {
    const view = open()
    await card(STEP_1)
    await skip()
    noCard()
    expect(screen.getByRole('link', { name: '進入教室：哲學入門 A 班' })).toHaveFocus()
    expect(screen.getAllByText('想再看一次，按頁尾的「使用說明」。').length).toBeGreaterThan(0)
    view.unmount()

    const checks = countChecks(() => pageOf([]))
    const again = open()
    await screen.findByRole('list', { name: '目前有可選活動的教室' })
    noCard()
    expect(checks).toEqual([])
    again.unmount()

    open('/', { ...student, id: '00000000-0000-4000-8000-000000000009' })
    await card(STEP_1)
  })

  it('does not come back in the same visit when the browser refuses to store the choice', async () => {
    const refuse = vi.spyOn(Storage.prototype, 'setItem').mockImplementation(() => { throw new Error('denied') })
    open()
    await card(STEP_1)
    await userEvent.keyboard('{Escape}')
    const nav = screen.getByRole('navigation', { name: '主導覽' })
    await userEvent.click(within(nav).getByRole('link', { name: /個人練習/ }))
    await screen.findByRole('heading', { level: 1, name: '個人練習' })
    await userEvent.click(within(nav).getByRole('link', { name: /我的教室/ }))
    await screen.findByRole('list', { name: '目前有可選活動的教室' })
    noCard()
    refuse.mockRestore()
  })

  it('replays from step 1 on any page, whatever the account has done', async () => {
    localStorage.setItem(`onboarding-skipped:${student.id}`, '1')
    countChecks(() => pageOf([makeConversation()]))
    open('/practice')
    await screen.findByRole('button', { name: '開始練習：勇氣是一種知識嗎？' })
    const shown: (string | null)[] = []
    const watch = new MutationObserver(() => {
      const title = document.querySelector('[role="dialog"] h2')?.textContent
      if (title && title !== shown.at(-1)) shown.push(title)
    })
    watch.observe(document.body, { subtree: true, childList: true })
    await userEvent.click(screen.getByRole('button', { name: '使用說明' }))
    await card(STEP_1)
    watch.disconnect()
    expect(shown).toEqual([STEP_1])
  })

  it('ends when the student goes elsewhere, so an old conversation opens without the last step', async () => {
    sessionStorage.setItem(SCENARIO, 'bare')
    const old = makeConversation({ turn_count: 3 })
    countChecks(() => pageOf([old]))
    server.use(http.get(`/api/conversations/${old.id}`, () => HttpResponse.json(makeDetail({ id: old.id, turn_count: 3 }, []))))
    open()
    await screen.findByRole('heading', { name: '目前沒有可選活動的教室。' })
    await userEvent.click(screen.getByRole('button', { name: '使用說明' }))
    noCard()
    await userEvent.click(within(screen.getByRole('navigation', { name: '主導覽' })).getByRole('link', { name: /我的對話/ }))
    const main = screen.getByRole('main')
    await userEvent.click((await within(main).findAllByRole('link', { name: new RegExp(`繼續對話|${old.title}`) }))[0]!)
    expect(await screen.findByRole('textbox')).toBeInTheDocument()
    noCard()
  })

  it('has no guide in the footer for teachers', async () => {
    server.use(http.get('/api/classrooms', () => HttpResponse.json([])))
    open('/teacher/classrooms', makeMe({ teacher: true }))
    expect(await screen.findByRole('button', { name: '紀錄與隱私' })).toBeInTheDocument()
    expect(screen.queryByRole('button', { name: '使用說明' })).not.toBeInTheDocument()
  })
})

it.each([
  ['en', 'Choose a classroom first', 'Step 1 of 3', ['Skip', 'Next']],
  ['es', 'Primero, elige un aula', 'Paso 1 de 3', ['Omitir', 'Siguiente']],
] as const)('speaks %s', async (lang, title, progress, buttons) => {
  open('/', student, lang)
  const dialog = await card(title)
  expect(within(dialog).getByText(progress)).toBeInTheDocument()
  expect(within(dialog).getAllByRole('button').map((button) => button.textContent)).toEqual(buttons)
})
