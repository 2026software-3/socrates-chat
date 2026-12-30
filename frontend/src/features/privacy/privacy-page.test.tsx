import { screen, waitFor, within } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { http } from 'msw'
import { describe, expect, it } from 'vitest'
import { apiError, makeMe, mockMe, renderApp } from '@/test/render'
import { server } from '@/test/server'

const title = { level: 1, name: '紀錄與隱私' } as const

describe('privacy page', () => {
  it('opens for visitors who are not signed in, without asking for anything but who they are', async () => {
    const asked: string[] = []
    server.events.on('request:start', ({ request }) => { asked.push(new URL(request.url).pathname) })
    mockMe(null)
    const { router } = renderApp(null, { route: '/privacy' })
    expect(screen.getByRole('heading', title)).toBeInTheDocument()
    await waitFor(() => expect(asked).toContain('/api/me'))
    await userEvent.selectOptions(screen.getByRole('combobox', { name: '語言' }), 'en')
    expect(await screen.findByRole('heading', { level: 1, name: 'Records & privacy' })).toBeInTheDocument()
    expect(router.state.location.pathname).toBe('/privacy')
    expect([...new Set(asked)]).toEqual(['/api/me'])
    server.events.removeAllListeners()
  })

  it.each([
    ['student', makeMe({ student: true })],
    ['teacher', makeMe({ teacher: true })],
    ['admin', makeMe({ admin: true })],
    ['an account that is not enabled yet', makeMe()],
    ['an account that must change its password', makeMe({ student: true }, { must_change_password: true })],
  ])('opens for %s', async (_, me) => {
    mockMe(me)
    const { router } = renderApp(null, { route: '/privacy' })
    expect(await screen.findByRole('heading', title)).toBeInTheDocument()
    expect(router.state.location.pathname).toBe('/privacy')
  })

  it.each(['account_disabled', 'maintenance'])('stays readable when the account answers %s', async (code) => {
    server.use(http.get('/api/me', () => apiError(code === 'maintenance' ? 503 : 403, code)))
    renderApp(null, { route: '/privacy' })
    expect(await screen.findByRole('heading', title)).toBeInTheDocument()
  })

  it('tells who can read what and where conversations and voice go', () => {
    mockMe(null)
    renderApp(null, { route: '/privacy' })
    const section = (name: string) => within(screen.getByRole('region', { name }))
    expect(section('教師看得到什麼').getByText(/自己教室裡已結束的活動對話.*已產生的邏輯樹/)).toBeInTheDocument()
    expect(section('教師看得到什麼').getByText(/個人練習.*看不到/)).toBeInTheDocument()
    expect(section('管理者看得到什麼').getByText(/資料庫和備份.*個人練習/)).toBeInTheDocument()
    expect(section('對話會送到哪裡').getByText(/教師為教室選定的 AI 供應商/)).toBeInTheDocument()
    expect(section('對話會送到哪裡').getByText(/較早建立的教室，教師尚未設定時，使用系統管理者設定的供應商/)).toBeInTheDocument()
    expect(section('對話會送到哪裡').getByText(/OpenAI 依其 API 資料政策/)).toBeInTheDocument()
    expect(section('語音會送到哪裡').getByText(/瀏覽器的廠商/)).toBeInTheDocument()
    expect(section('語音會送到哪裡').getByText('本系統的資料庫只保存辨識後的文字，不保存錄音。')).toBeInTheDocument()
    expect(section('保存與刪除').getByText(/永久刪除自己的對話/)).toBeInTheDocument()
  })

  it('is reached from the footer and leads back to the page it was opened from', async () => {
    mockMe(makeMe({ teacher: true }))
    const { router } = renderApp(null, { route: '/complaint?note=1#form' })
    await userEvent.click(await screen.findByRole('link', { name: '紀錄與隱私' }))
    expect(await screen.findByRole('heading', title)).toBeInTheDocument()
    expect(router.state.location.pathname).toBe('/privacy')

    await userEvent.click(screen.getByRole('link', { name: '返回' }))
    expect(router.state.location).toMatchObject({ pathname: '/complaint', search: '?note=1', hash: '#form' })
  })

  it('is reached from the login form and leads back to the form', async () => {
    mockMe(null)
    const { router } = renderApp(null, { route: '/login' })
    await userEvent.click(await screen.findByRole('link', { name: '紀錄與隱私' }))
    expect(await screen.findByRole('heading', title)).toBeInTheDocument()
    await userEvent.click(screen.getByRole('link', { name: '返回' }))
    expect(router.state.location).toMatchObject({ pathname: '/login', search: '?login' })
  })

  it('leads home when it was opened directly', () => {
    mockMe(null)
    renderApp(null, { route: '/privacy' })
    expect(screen.getByRole('link', { name: '返回' })).toHaveAttribute('href', '/')
  })
})
