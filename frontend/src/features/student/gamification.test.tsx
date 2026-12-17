import { screen, within } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { http, HttpResponse } from 'msw'
import { expect, it, vi } from 'vitest'
import { Layout } from '@/app/layout'
import { makeMe, mockMe, renderApp } from '@/test/render'
import { server } from '@/test/server'

vi.mock('@/lib/open-screens', () => ({
  openScreens: { achievements: true, pointsHistory: true, companion: true },
}))

it('opens the achievement and points history previews and uses only the real balance', async () => {
  mockMe(makeMe({ student: true }))
  const getBalance = vi.fn(() => HttpResponse.json({ balance: 0 }))
  server.use(http.get('/api/tasks', () => HttpResponse.json([])), http.get('/api/points', getBalance))
  renderApp(null, { route: '/tasks' })

  const user = userEvent.setup()
  await user.click(await screen.findByRole('tab', { name: '成就' }))
  expect(screen.getByRole('heading', { name: '成就圖鑑' })).toBeInTheDocument()
  expect(screen.getByText('目前無法顯示個人成就。')).toBeInTheDocument()
  await user.click(screen.getByRole('tab', { name: '紀錄' }))
  const history = screen.getByRole('tabpanel')
  expect(within(history).getByText('0')).toBeInTheDocument()
  expect(within(history).getByRole('img', { name: '近七天點數走勢' })).toBeInTheDocument()
  await user.click(within(history).getByRole('button', { name: '花費' }))
  expect(within(history).getByRole('button', { name: '花費' })).toHaveAttribute('aria-pressed', 'true')
  expect(within(history).getByText('目前無法顯示點數收支紀錄。')).toBeInTheDocument()
  expect(getBalance).toHaveBeenCalledTimes(1)
  await user.click(screen.getByRole('tab', { name: '任務' }))
  expect(screen.getByText('目前沒有任務。')).toBeInTheDocument()
})

it('opens the dressing preview, switches categories, and keeps saving and sharing unavailable', async () => {
  mockMe(makeMe({ student: true }))
  renderApp(null, { route: '/companion' })

  const user = userEvent.setup()
  expect(await screen.findByRole('heading', { name: '我的蘇格拉底' })).toBeInTheDocument()
  expect(screen.getByRole('button', { name: '分享我的蘇格拉底' })).toBeDisabled()
  await user.click(screen.getByRole('link', { name: '編輯' }))
  expect(await screen.findByRole('link', { name: '換裝' })).toHaveAttribute('aria-current', 'page')
  await user.click(screen.getByRole('tab', { name: '鞋子' }))
  expect(screen.getByRole('tab', { name: '鞋子' })).toHaveAttribute('aria-selected', 'true')
  expect(screen.getByRole('button', { name: '儲存' })).toBeDisabled()
  expect(screen.getByRole('button', { name: '配戴' })).toBeDisabled()
  await user.click(screen.getByRole('link', { name: '退出' }))
  expect(await screen.findByRole('link', { name: '我的造型' })).toHaveAttribute('aria-current', 'page')
})

it('retains the student shell balance on a non-gamification page', async () => {
  mockMe(makeMe({ student: true }, { language: 'en' }))
  server.use(http.get('/api/points', () => HttpResponse.json({ balance: 12345 })))
  renderApp(null, { route: '/account', lang: 'en' })

  const header = await screen.findByRole('banner')
  expect(await within(header).findByText('12,345')).toBeInTheDocument()
  expect(within(header).getByText('Points')).toBeInTheDocument()
})

it('does not load a balance for a teacher or expose student previews', async () => {
  mockMe(makeMe({ teacher: true }))
  const getBalance = vi.fn(() => HttpResponse.json({ balance: 100 }))
  server.use(http.get('/api/points', getBalance), http.get('/api/classrooms', () => HttpResponse.json([])))
  renderApp(null, { route: '/companion/dress' })

  const header = await screen.findByRole('banner')
  expect(within(header).queryByText('點數')).not.toBeInTheDocument()
  expect(screen.queryByRole('heading', { name: '我的蘇格拉底' })).not.toBeInTheDocument()
  expect(getBalance).not.toHaveBeenCalled()
})

it('keeps the student balance outside the focused conversation shell', async () => {
  const student = makeMe({ student: true })
  mockMe(student)
  const getBalance = vi.fn(() => HttpResponse.json({ balance: 100 }))
  server.use(http.get('/api/points', getBalance))
  renderApp(<Layout me={student}><p>合成對話內容</p></Layout>, { route: '/conversations/test' })

  expect(await screen.findByText('合成對話內容')).toBeInTheDocument()
  expect(screen.queryByText('點數')).not.toBeInTheDocument()
  expect(getBalance).not.toHaveBeenCalled()
})
