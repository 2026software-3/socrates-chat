import { screen, waitFor, within } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { http, HttpResponse } from 'msw'
import { apiError, makeMe, mockMe, renderApp } from '@/test/render'
import { server } from '@/test/server'

// happy-dom has no WebGL, so these tests see the still version of the entry.
const openEntry = async (route = '/login', lang?: 'en' | 'es') => {
  mockMe(null)
  renderApp(null, { route, lang })
  return screen.findByRole('heading', { name: /問題是他的|The questions are his|Las preguntas son suyas/ })
}

it('introduces the product before the login form', async () => {
  expect(await openEntry()).toHaveTextContent('問題是他的，句點由你落下')
  const talk = screen.getByRole('region', { name: '示意對話' })
  expect(within(talk).queryByText('示意對話')).not.toBeInTheDocument()
  expect(within(talk).getAllByRole('listitem').map((line) => line.textContent)).toEqual([
    expect.stringMatching(/你.*勇敢就是不怕。/),
    expect.stringMatching(/蘇格拉底.*不知道危險的人，也算勇敢嗎？/),
    expect.stringMatching(/你.*不算，要知道危險。/),
    expect.stringMatching(/蘇格拉底.*知道危險，還會不怕嗎？/),
    expect.stringMatching(/你.*會怕，但還是去做。/),
    expect.stringMatching(/蘇格拉底.*那你一開始說的「不怕」呢？/),
    expect.stringMatching(/你.*要改。勇敢是怕，還是去做。/),
  ])
  expect(screen.getByRole('heading', { name: '登入' })).toBeInTheDocument()
})

it('goes straight to the form from the header', async () => {
  await openEntry()
  await userEvent.click(screen.getByRole('button', { name: '前往登入' }))
  expect(screen.getByLabelText('學號或電子郵件')).toHaveFocus()
})

it('tells what every place on the map offers, without needing a pointer', async () => {
  await openEntry()
  const places = within(screen.getByRole('list', { name: '地圖上的地方' })).getAllByRole('listitem')
  expect(places.map((place) => place.textContent)).toEqual([
    '南柱廊：參加老師開的討論活動',
    '圓堂：自己選題目，和 AI 練習討論',
    '宙斯柱廊：繼續對話，回看學習總結',
    '名祖英雄碑：完成任務，累積思辨點數',
    '赫菲斯托斯神殿：用點數兌換蘇格拉底的部件',
    '檔案館：查看學習統計，設定隱私',
    '王者柱廊：從這裡登入',
  ])
})

it.each([
  ['en', 'The questions are his. The full stop is yours.', 'Sample dialogue', 'Log in'],
  ['es', 'Las preguntas son suyas. El punto final es tuyo.', 'Diálogo de ejemplo', 'Iniciar sesión'],
] as const)('is translated (%s)', async (lang, title, talk, login) => {
  expect(await openEntry('/login', lang)).toHaveAccessibleName(title)
  expect(screen.getByRole('region', { name: talk })).toBeInTheDocument()
  expect(screen.getByRole('heading', { name: login })).toBeInTheDocument()
})

it('explains a cancelled Google login next to the form', async () => {
  await openEntry('/login?error=access_denied')
  expect(screen.getByRole('alert')).toHaveTextContent('你取消了授權，尚未登入。')
  expect(screen.getByRole('main')).toHaveAttribute('data-start', 'login')
})

it('keeps announcements and the maintenance notice on the login page', async () => {
  server.use(http.get('/api/announcements', () => HttpResponse.json({ maintenance: true, announcements: [
    { id: '00000000-0000-4000-8000-0000000000a1', kind: 'downtime', text: '今晚十點維護' },
  ] })))
  await openEntry()
  expect(await screen.findByText('今晚十點維護')).toBeInTheDocument()
  expect(screen.getByText('系統維護中，目前僅管理者可登入。')).toBeInTheDocument()
})

it('opens at the form for someone who has logged in on this device before', async () => {
  let loggedIn = false
  server.use(
    http.get('/api/me', () => (loggedIn ? HttpResponse.json(makeMe({ student: true })) : apiError(401, 'unauthorized'))),
    http.post('/api/auth/login', () => { loggedIn = true; return HttpResponse.json({ must_change_password: false }) }),
  )
  const first = renderApp(null, { route: '/login' })
  expect(await screen.findByRole('main')).toHaveAttribute('data-start', 'story')
  await userEvent.type(screen.getByLabelText('學號或電子郵件'), 'a@example.com')
  await userEvent.type(screen.getByLabelText('密碼'), 'password-123')
  await userEvent.click(screen.getByRole('button', { name: '登入' }))
  await screen.findByRole('navigation', { name: '主導覽' })
  first.unmount()

  loggedIn = false
  renderApp(null, { route: '/login' })
  await waitFor(() => expect(screen.getByRole('main')).toHaveAttribute('data-start', 'login'))
})
