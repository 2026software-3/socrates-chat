import { act, screen, waitFor, within } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { http, HttpResponse } from 'msw'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import { apiError, makeMe, mockMe, renderApp } from '@/test/render'
import { server } from '@/test/server'

const view = vi.hoisted(() => ({ equip: vi.fn(), draw: vi.fn(), dispose: vi.fn() }))
const loadView = vi.hoisted(() => vi.fn())
vi.mock('@/components/vedute/companion/load-view', () => ({ loadView }))

type Worn = { clothes: string | null; shoes: string | null; accessory: string | null; hat: string | null }
const plain: Worn = { clothes: 'robe_classic', shoes: 'sandals', accessory: null, hat: null }
const part = (id: string, category: string, name: string, owned = true) => ({
  id, category, sort_order: 1, name_zh_tw: name, name_en: `${id} en`, name_es: `${id} es`, price: 30, enabled: true, owned,
})
const parts = [
  part('robe_classic', 'clothes', '古典長袍'),
  part('sandals', 'shoes', '涼鞋'),
  part('round', 'accessory', '復古圓框眼鏡'),
  part('hoop', 'accessory', '圓圈耳環'),
  part('olive_wreath', 'hat', '橄欖枝頭冠'),
  part('straw_hat', 'hat', '草帽', false),
]
const outfits = (changes: Partial<Record<1 | 2 | 3, Partial<Worn>>> = {}) =>
  ([1, 2, 3] as const).map((number) => ({ number, active: number === 1, ...plain, ...changes[number] }))

/** 後端：讀取回傳目前儲存的造型，儲存就取代那一套。 */
function backend(changes?: Parameters<typeof outfits>[0]) {
  const saved = outfits(changes)
  const requests: { number: number; body: Worn }[] = []
  server.use(
    http.get('/api/parts', () => HttpResponse.json(parts)),
    http.get('/api/outfits', () => HttpResponse.json(saved)),
    http.put('/api/outfits/:number', async ({ params, request }) => {
      const number = Number(params.number)
      const body = await request.json() as Worn
      requests.push({ number, body })
      for (const outfit of saved) outfit.active = outfit.number === number
      saved[number - 1] = { ...saved[number - 1], ...body } as (typeof saved)[number]
      return HttpResponse.json(saved[number - 1])
    }),
    http.put('/api/outfits/:number/active', ({ params }) => {
      for (const outfit of saved) outfit.active = outfit.number === Number(params.number)
      return new HttpResponse(null, { status: 204 })
    }),
  )
  return requests
}

const card = (name: string) => screen.getByRole('region', { name })
const press = (name: string, button: string) => userEvent.click(within(card(name)).getByRole('button', { name: button }))
const tab = (name: string) => userEvent.click(screen.getByRole('tab', { name }))
const toast = () => document.querySelector('.vedute-toast')?.textContent
const lastWorn = () => view.equip.mock.lastCall?.[0]

beforeEach(() => {
  vi.clearAllMocks()
  loadView.mockResolvedValue({ createView: () => view })
  mockMe(makeMe({ student: true }))
})

describe('my outfits', () => {
  it('shows each saved outfit in 3D and in words', async () => {
    backend({ 2: { accessory: 'round', shoes: null } })
    renderApp(null, { route: '/companion' })

    const worn = await screen.findByRole('list', { name: '目前穿戴' })
    expect(within(worn).getAllByRole('listitem').map((item) => item.textContent)).toEqual([
      '衣服古典長袍', '鞋子涼鞋', '配件未穿戴', '帽子未穿戴',
    ])
    await tab('造型 2')
    expect(within(worn).getAllByRole('listitem').map((item) => item.textContent)).toEqual([
      '衣服古典長袍', '鞋子未穿戴', '配件復古圓框眼鏡', '帽子未穿戴',
    ])
    await waitFor(() => expect(lastWorn()).toEqual({ ...plain, accessory: 'round', shoes: null }))
    expect(screen.queryByRole('button', { name: /分享/ })).not.toBeInTheDocument()

    await userEvent.click(screen.getByRole('link', { name: '編輯' }))
    expect(await screen.findByRole('tab', { name: '造型 2' })).toHaveAttribute('aria-selected', 'true')
    expect(screen.getByRole('link', { name: '換裝' })).toHaveAttribute('aria-current', 'page')
  })

  it('explains a failed read and recovers with retry', async () => {
    backend()
    server.use(http.get('/api/outfits', () => apiError(500, 'internal', 'req-outfits'), { once: true }))
    renderApp(null, { route: '/companion' })

    const alert = await screen.findByRole('alert')
    expect(alert).toHaveTextContent('req-outfits')
    await userEvent.click(within(alert).getByRole('button', { name: '重試' }))
    expect(await screen.findByRole('list', { name: '目前穿戴' })).toBeInTheDocument()
    expect(screen.queryByText(/req-outfits/)).not.toBeInTheDocument()
  })
})

describe('the outfit in use', () => {
  const chosen = () => within(screen.getByRole('tablist', { name: '我的造型' })).getByRole('tab', { selected: true }).textContent

  it('starts with outfit 1 and puts on the one the student chooses', async () => {
    backend()
    const { unmount } = renderApp(null, { route: '/companion' })
    expect(await screen.findByRole('tab', { name: '造型 1' })).toHaveAttribute('aria-selected', 'true')

    await tab('造型 2')
    await waitFor(() => expect(toast()).toContain('已換上造型 2。'))
    expect(chosen()).toBe('造型 2')

    unmount()
    renderApp(null, { route: '/companion' })
    expect(await screen.findByRole('tab', { name: '造型 2' })).toHaveAttribute('aria-selected', 'true')
  })

  it('changes the avatar at the top right after choosing or saving an outfit', async () => {
    backend({ 2: { hat: 'olive_wreath' } })
    renderApp(null, { route: '/companion' })
    const avatar = (id: string) => screen.getByRole('banner').querySelector(`[data-slot="avatar"] img[src*="companion-avatars/${id}"]`)
    await screen.findByRole('list', { name: '目前穿戴' })
    await waitFor(() => expect(avatar('robe_classic')).toBeInTheDocument())
    expect(avatar('olive_wreath')).toBeNull()

    await tab('造型 2')
    await waitFor(() => expect(avatar('olive_wreath')).toBeInTheDocument())

    await userEvent.click(screen.getByRole('link', { name: '編輯' }))
    await screen.findByRole('button', { name: '儲存' })
    await tab('配件')
    await press('復古圓框眼鏡', '配戴')
    expect(avatar('round')).toBeNull()
    await userEvent.click(screen.getByRole('button', { name: '儲存' }))
    await waitFor(() => expect(avatar('round')).toBeInTheDocument())
  })

  it('opens first in the dressing room unless the address names another outfit', async () => {
    backend()
    const { unmount } = renderApp(null, { route: '/companion' })
    await userEvent.click(await screen.findByRole('tab', { name: '造型 3' }))
    await waitFor(() => expect(toast()).toContain('已換上造型 3。'))
    await userEvent.click(screen.getByRole('link', { name: '換裝' }))
    await screen.findByRole('button', { name: '儲存' })
    expect(chosen()).toBe('造型 3')

    unmount()
    renderApp(null, { route: '/companion/dress?look=2' })
    await screen.findByRole('button', { name: '儲存' })
    expect(chosen()).toBe('造型 2')
  })

  it('puts on an outfit when it is saved, but not when it is only looked at while dressing', async () => {
    backend()
    renderApp(null, { route: '/companion/dress' })
    await screen.findByRole('region', { name: '古典長袍' })
    await tab('造型 3')
    await userEvent.click(screen.getByRole('link', { name: '退出' }))
    await screen.findByRole('list', { name: '目前穿戴' })
    expect(chosen()).toBe('造型 1')

    await userEvent.click(screen.getByRole('link', { name: '換裝' }))
    await screen.findByRole('region', { name: '古典長袍' })
    await tab('造型 2')
    await press('古典長袍', '卸下')
    await userEvent.click(screen.getByRole('button', { name: '儲存' }))
    await waitFor(() => expect(toast()).toContain('造型 2 已儲存並換上。'))
    await userEvent.click(screen.getByRole('link', { name: '我的造型' }))
    await waitFor(() => expect(within(screen.getByRole('list', { name: '目前穿戴' })).getAllByRole('listitem')[0]).toHaveTextContent('衣服未穿戴'))
    expect(chosen()).toBe('造型 2')
  })

  it('sends quick choices one at a time and ends on the last one', async () => {
    backend()
    const sent: number[] = []
    let answer = () => {}
    server.use(http.put('/api/outfits/:number/active', async ({ params }) => {
      sent.push(Number(params.number))
      if (sent.length === 1) await new Promise<void>((resolve) => { answer = resolve })
      return new HttpResponse(null, { status: 204 })
    }))
    renderApp(null, { route: '/companion' })
    await userEvent.click(await screen.findByRole('tab', { name: '造型 2' }))
    await waitFor(() => expect(sent).toEqual([2]))
    await tab('造型 1')
    await tab('造型 3')
    expect(sent).toEqual([2])
    answer()
    await waitFor(() => expect(toast()).toContain('已換上造型 3。'))
    expect(sent).toEqual([2, 3])
    expect(chosen()).toBe('造型 3')
  })

  it('goes back to the outfit still in use and shows the report code when the change fails', async () => {
    backend()
    server.use(http.put('/api/outfits/2/active', () => apiError(500, 'internal', 'req-active')))
    renderApp(null, { route: '/companion' })
    await userEvent.click(await screen.findByRole('tab', { name: '造型 2' }))
    await waitFor(() => expect(toast()).toContain('req-active'))
    expect(chosen()).toBe('造型 1')
  })
})

describe('dressing', () => {
  it('replaces only the part of the same category and keeps the saved outfit after reopening', async () => {
    const requests = backend()
    const { unmount } = renderApp(null, { route: '/companion/dress' })

    expect(await screen.findByRole('button', { name: '儲存' })).toBeDisabled()
    await tab('配件')
    await press('復古圓框眼鏡', '配戴')
    await press('圓圈耳環', '配戴')
    expect(within(card('復古圓框眼鏡')).getByRole('button', { name: '配戴' })).toBeInTheDocument()
    expect(within(card('圓圈耳環')).getByRole('button', { name: '卸下' })).toBeInTheDocument()
    expect(screen.getByText('目前穿戴：古典長袍、涼鞋和圓圈耳環')).toBeInTheDocument()
    expect(screen.getByText('尚未儲存')).toBeInTheDocument()
    await waitFor(() => expect(lastWorn()).toEqual({ ...plain, accessory: 'hoop' }))

    await userEvent.click(screen.getByRole('button', { name: '儲存' }))
    await waitFor(() => expect(toast()).toContain('造型 1 已儲存並換上。'))
    expect(requests).toEqual([{ number: 1, body: { ...plain, accessory: 'hoop' } }])
    expect(screen.getByRole('button', { name: '儲存' })).toBeDisabled()
    expect(screen.queryByText('尚未儲存')).not.toBeInTheDocument()

    unmount()
    renderApp(null, { route: '/companion/dress' })
    expect(await screen.findByText('目前穿戴：古典長袍、涼鞋和圓圈耳環')).toBeInTheDocument()
  })

  it('lists only owned parts and points to the store for more', async () => {
    backend()
    renderApp(null, { route: '/companion/dress' })
    await screen.findByRole('region', { name: '古典長袍' })
    await tab('帽子')
    expect(card('橄欖枝頭冠')).toBeInTheDocument()
    expect(screen.queryByRole('region', { name: '草帽' })).not.toBeInTheDocument()
    expect(screen.getByRole('link', { name: '到商店解鎖更多' })).toHaveAttribute('href', '/parts')
  })

  it('takes everything off, can undo it, and saves empty slots', async () => {
    const requests = backend({ 1: { hat: 'olive_wreath' } })
    renderApp(null, { route: '/companion/dress' })
    await userEvent.click(await screen.findByRole('button', { name: '清除' }))
    expect(screen.getByText('目前沒有穿戴任何部件')).toBeInTheDocument()
    expect(screen.getByRole('button', { name: '清除' })).toBeDisabled()

    await userEvent.click(screen.getByRole('button', { name: '復原' }))
    expect(screen.getByText('目前穿戴：古典長袍、涼鞋和橄欖枝頭冠')).toBeInTheDocument()
    expect(screen.getByRole('button', { name: '儲存' })).toBeDisabled()

    await userEvent.click(screen.getByRole('button', { name: '清除' }))
    await userEvent.click(screen.getByRole('button', { name: '儲存' }))
    await waitFor(() => expect(requests).toEqual([
      { number: 1, body: { clothes: null, shoes: null, accessory: null, hat: null } },
    ]))
  })

  it('keeps changes per outfit and asks before leaving without saving', async () => {
    const requests = backend()
    renderApp(null, { route: '/companion/dress' })
    await screen.findByRole('region', { name: '古典長袍' })
    await press('古典長袍', '卸下')
    await tab('造型 3')
    expect(screen.queryByText('尚未儲存')).not.toBeInTheDocument()
    await tab('造型 1')
    expect(screen.getByText('尚未儲存')).toBeInTheDocument()

    await userEvent.click(screen.getByRole('link', { name: '退出' }))
    const dialog = await screen.findByRole('alertdialog', { name: '不儲存就退出？' })
    expect(dialog).toHaveTextContent('造型 1')
    await userEvent.click(within(dialog).getByRole('button', { name: '取消' }))
    expect(screen.getByText('尚未儲存')).toBeInTheDocument()

    await userEvent.click(screen.getByRole('link', { name: '退出' }))
    await userEvent.click(within(await screen.findByRole('alertdialog')).getByRole('button', { name: '不儲存' }))
    expect(await screen.findByRole('link', { name: '我的造型' })).toHaveAttribute('aria-current', 'page')
    expect(requests).toEqual([])
  })

  it('leaves at once when nothing changed', async () => {
    backend()
    renderApp(null, { route: '/companion/dress' })
    await screen.findByRole('region', { name: '古典長袍' })
    await userEvent.click(screen.getByRole('link', { name: '退出' }))
    expect(await screen.findByRole('link', { name: '我的造型' })).toHaveAttribute('aria-current', 'page')
    expect(screen.queryByRole('alertdialog')).not.toBeInTheDocument()
  })

  describe('leaving from anywhere', () => {
    const dialog = () => screen.findByRole('alertdialog', { name: '不儲存就退出？' })

    /** 從「我的造型」進到「換裝」，上一頁才有地方可回。 */
    async function dress({ change = true } = {}) {
      const requests = backend()
      const { router } = renderApp(null, { route: '/companion' })
      await userEvent.click(await screen.findByRole('link', { name: '編輯' }))
      await screen.findByRole('region', { name: '古典長袍' })
      if (change) await press('古典長袍', '卸下')
      return { router, requests, path: () => router.state.location.pathname }
    }

    const nav = (name: string) => within(screen.getByRole('navigation', { name }))
    it.each([
      ['the 我的造型 tab', '/companion', () => screen.getByRole('link', { name: '我的造型' })],
      ['the 商店 tab', '/parts', () => screen.getByRole('link', { name: '商店' })],
      ['到商店解鎖更多', '/parts', () => screen.getByRole('link', { name: '到商店解鎖更多' })],
      ['the sidebar', '/tasks', () => nav('主導覽').getByRole('link', { name: /任務/ })],
      ['the plan', '/tasks', () => document.querySelector('[data-vedute-sidebar] [data-building="heroes"]')!],
      ['the phone tab bar', '/practice', () => nav('主要區域').getByRole('link', { name: /個人練習/ })],
      ['the header link', '/', () => within(screen.getByRole('banner')).getByRole('link', { name: '蘇格拉底・教室' })],
    ])('asks when leaving by %s', async (_, to, target) => {
      const { path, requests } = await dress()
      await userEvent.click(target())
      await userEvent.click(within(await dialog()).getByRole('button', { name: '取消' }))
      await waitFor(() => expect(screen.queryByRole('alertdialog')).not.toBeInTheDocument())
      expect(path()).toBe('/companion/dress')
      expect(screen.getByText('目前穿戴：涼鞋')).toBeInTheDocument()

      await userEvent.click(target())
      await userEvent.click(within(await dialog()).getByRole('button', { name: '不儲存' }))
      await waitFor(() => expect(path()).toBe(to))
      expect(screen.queryByRole('alertdialog')).not.toBeInTheDocument()
      expect(requests).toEqual([])
    })

    it('asks when going back or forward', async () => {
      const { router, path } = await dress({ change: false })
      await userEvent.click(screen.getByRole('link', { name: '商店' }))
      await waitFor(() => expect(path()).toBe('/parts'))
      await act(() => router.navigate(-1))
      await screen.findByRole('button', { name: '儲存' })
      await press('古典長袍', '卸下')

      for (const [delta, to] of [[1, '/parts'], [-1, '/companion']] as const) {
        await act(() => router.navigate(delta))
        await userEvent.click(within(await dialog()).getByRole('button', { name: '取消' }))
        await waitFor(() => expect(screen.queryByRole('alertdialog')).not.toBeInTheDocument())
        expect(path()).toBe('/companion/dress')
        expect(screen.getByText('目前穿戴：涼鞋')).toBeInTheDocument()

        await act(() => router.navigate(delta))
        await userEvent.click(within(await dialog()).getByRole('button', { name: '不儲存' }))
        await waitFor(() => expect(path()).toBe(to))
        // 網址先變、畫面後換；換裝頁離開畫面之前仍會攔下導覽
        await waitFor(() => expect(screen.queryByRole('button', { name: '儲存' })).not.toBeInTheDocument())
        if (delta === 1) {
          await act(() => router.navigate(-1))
          await screen.findByRole('button', { name: '儲存' })
          await press('古典長袍', '卸下')
        }
      }
    })

    /** 瀏覽器只在事件被取消時顯示內建的離開提醒。 */
    const unloadAsks = () => !window.dispatchEvent(new Event('beforeunload', { cancelable: true }))

    it('uses the browser prompt for reloading or closing only while something is unsaved', async () => {
      const { path } = await dress({ change: false })
      expect(unloadAsks()).toBe(false)
      await press('古典長袍', '卸下')
      expect(unloadAsks()).toBe(true)
      await userEvent.click(screen.getByRole('button', { name: '儲存' }))
      await waitFor(() => expect(toast()).toContain('造型 1 已儲存並換上。'))
      expect(unloadAsks()).toBe(false)

      await userEvent.click(screen.getByRole('link', { name: '商店' }))
      await waitFor(() => expect(path()).toBe('/parts'))
      expect(screen.queryByRole('alertdialog')).not.toBeInTheDocument()
    })

    it.each([
      ['a tab', (_: Awaited<ReturnType<typeof dress>>) => userEvent.click(screen.getByRole('link', { name: '商店' })), '/parts'],
      ['going back', ({ router }: Awaited<ReturnType<typeof dress>>) => act(() => router.navigate(-1)), '/companion'],
    ])('does not ask on %s when nothing changed', async (_, go, to) => {
      const page = await dress({ change: false })
      await go(page)
      await waitFor(() => expect(page.path()).toBe(to))
      expect(screen.queryByRole('alertdialog')).not.toBeInTheDocument()
    })

    it('goes on without asking once a save that was under way succeeds', async () => {
      const { path } = await dress()
      let answer = () => {}
      server.use(http.put('/api/outfits/1', async () => {
        await new Promise<void>((resolve) => { answer = resolve })
        return HttpResponse.json({ number: 1, active: true, ...plain, clothes: null })
      }))
      await userEvent.click(screen.getByRole('button', { name: '儲存' }))
      await userEvent.click(screen.getByRole('link', { name: '商店' }))
      await dialog()
      answer()
      await waitFor(() => expect(path()).toBe('/parts'))
      await waitFor(() => expect(screen.queryByRole('alertdialog')).not.toBeInTheDocument()) // the address changes before the page does
    })

    it('does not hold back a sign-out', async () => {
      const { path } = await dress()
      server.use(http.post('/api/auth/logout', () => new HttpResponse(null, { status: 204 })))
      await userEvent.click(within(screen.getByRole('banner')).getByRole('button', { name: 'Test User' }))
      await userEvent.click(await screen.findByRole('button', { name: '登出' }))
      await waitFor(() => expect(path()).toBe('/login'))
    })
  })

  it('takes off a refused part after rereading what the student owns, so the rest can be saved', async () => {
    const requests = backend()
    let refused = false
    server.use(
      http.get('/api/parts', () => HttpResponse.json(refused ? parts.filter(({ id }) => id !== 'round') : parts)),
      http.put('/api/outfits/1', () => {
        refused = true
        return apiError(409, 'part_not_owned')
      }, { once: true }),
    )
    renderApp(null, { route: '/companion/dress' })
    await screen.findByRole('region', { name: '古典長袍' })
    await press('古典長袍', '卸下')
    await tab('配件')
    await press('復古圓框眼鏡', '配戴')
    await userEvent.click(screen.getByRole('button', { name: '儲存' }))

    await waitFor(() => expect(toast()).toContain('造型裡有你尚未擁有的部件'))
    expect(document.querySelector('[data-effect]')).toHaveAttribute('data-effect', 'worn')
    await waitFor(() => expect(screen.getByText('目前穿戴：涼鞋')).toBeInTheDocument())
    await userEvent.click(screen.getByRole('button', { name: '儲存' }))
    await waitFor(() => expect(requests).toEqual([{ number: 1, body: { ...plain, clothes: null } }]))
  })

  it('keeps the draft and shows the report code when saving fails', async () => {
    backend()
    server.use(http.put('/api/outfits/1', () => apiError(500, 'internal', 'req-save')))
    renderApp(null, { route: '/companion/dress' })
    await screen.findByRole('region', { name: '古典長袍' })
    await press('古典長袍', '卸下')
    await userEvent.click(screen.getByRole('button', { name: '儲存' }))
    await waitFor(() => expect(toast()).toContain('req-save'))
    expect(screen.getByText('目前穿戴：涼鞋')).toBeInTheDocument()
    expect(screen.getByRole('button', { name: '儲存' })).toBeEnabled()
  })

  it('still dresses and saves without WebGL 2', async () => {
    const requests = backend()
    loadView.mockRejectedValue(new Error('WebGL 2 unavailable'))
    vi.spyOn(console, 'warn').mockImplementation(() => {})
    renderApp(null, { route: '/companion/dress' })
    expect(await screen.findByText(/無法顯示 3D/)).toBeInTheDocument()
    await tab('帽子')
    await press('橄欖枝頭冠', '配戴')
    expect(screen.getByText('目前穿戴：古典長袍、涼鞋和橄欖枝頭冠')).toBeInTheDocument()
    await userEvent.click(screen.getByRole('button', { name: '儲存' }))
    await waitFor(() => expect(requests).toHaveLength(1))
  })

  it('uses the part names of the chosen language', async () => {
    mockMe(makeMe({ student: true }, { language: 'es' }))
    backend()
    renderApp(null, { route: '/companion/dress', lang: 'es' })
    expect(await screen.findByRole('region', { name: 'robe_classic es' })).toBeInTheDocument()
    expect(screen.getByRole('button', { name: 'Guardar' })).toBeInTheDocument()
  })
})
