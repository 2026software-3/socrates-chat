import { screen, waitFor, within } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { http, HttpResponse } from 'msw'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import { findToast, makeMe, mockMe, renderApp } from '@/test/render'
import { server } from '@/test/server'

const view = vi.hoisted(() => ({ equip: vi.fn(), draw: vi.fn(), dispose: vi.fn() }))
const loadView = vi.hoisted(() => vi.fn())
vi.mock('@/components/vedute/companion/load-view', () => ({ loadView }))

const part = { id: 'synthetic', category: 'hat', sort_order: 9, name_zh_tw: '測試部件', name_en: 'Test part', name_es: 'Pieza de prueba', price: 30, enabled: true, owned: false }

const toastText = () => [...document.querySelectorAll('.vedute-toast')].map((toast) => toast.textContent).join(' ')

const UNLOCK = /^解鎖，/

async function unlock(index = 0) {
  await userEvent.click((await screen.findAllByRole('button', { name: UNLOCK }))[index]!)
  const confirm = within(await screen.findByRole('alertdialog')).getByRole('button', { name: '解鎖' })
  await waitFor(() => expect(confirm).toBeEnabled())
  await userEvent.click(confirm)
}

describe('part purchase', () => {
  beforeEach(() => mockMe(makeMe({ student: true })))

  it('shows the same price button on every part and a same-size owned box', async () => {
    server.use(
      http.get('/api/parts', () => HttpResponse.json([
        part,
        { ...part, id: 'dear', name_zh_tw: '昂貴部件', price: 80 },
        { ...part, id: 'mine', name_zh_tw: '已有部件', owned: true },
      ])),
      http.get('/api/points', () => HttpResponse.json({ balance: 50 })),
    )
    renderApp(null, { route: '/parts' })
    const card = (name: string) => screen.getByRole('heading', { name }).closest('section') as HTMLElement
    expect(await screen.findByRole('button', { name: '解鎖，30 點' })).toHaveTextContent('30 點')
    expect(within(card('昂貴部件')).getByRole('button', { name: '解鎖，80 點' })).toBeEnabled()
    expect(within(card('已有部件')).queryByRole('button')).not.toBeInTheDocument()
    expect(within(card('已有部件')).getByText('已擁有')).toBeInTheDocument()
    expect(screen.queryByText(/還差/)).not.toBeInTheDocument()
  })

  it('offers a retry inside the dialog when the balance cannot be reloaded', async () => {
    let fail = false
    server.use(
      http.get('/api/parts', () => HttpResponse.json([part])),
      http.get('/api/points', () => fail
        ? HttpResponse.json({ error: { code: 'internal', request_id: 'points' } }, { status: 500 })
        : HttpResponse.json({ balance: 50 })),
    )
    renderApp(null, { route: '/parts' })
    const button = await screen.findByRole('button', { name: '解鎖，30 點' })
    fail = true
    await userEvent.click(button)
    const dialog = await screen.findByRole('alertdialog', { name: '解鎖「測試部件」？' })
    expect(await within(dialog).findByText('無法讀取點數餘額。')).toBeInTheDocument()
    expect(within(dialog).queryByText(/餘額 50/)).not.toBeInTheDocument()
    expect(within(dialog).getByRole('button', { name: '解鎖' })).toBeDisabled()
    fail = false
    await userEvent.click(within(dialog).getByRole('button', { name: '重試' }))
    expect(await within(dialog).findByText('餘額 50 → 20 點')).toBeInTheDocument()
    await waitFor(() => expect(within(dialog).getByRole('button', { name: '解鎖' })).toBeEnabled())
  })

  it('keeps the acknowledge dialog when points arrive after it opened', async () => {
    let balance = 50
    let release = () => {}
    const slow = new Promise<void>((resolve) => { release = resolve })
    let opened = false
    const posted: string[] = []
    server.use(
      http.get('/api/parts', () => HttpResponse.json([{ ...part, price: 80 }])),
      http.get('/api/points', async () => {
        if (opened) await slow
        return HttpResponse.json({ balance })
      }),
      http.post('/api/parts/synthetic/purchase', () => { posted.push('x'); return HttpResponse.json({ ...part, owned: true }) }),
    )
    renderApp(null, { route: '/parts' })
    const button = await screen.findByRole('button', { name: '解鎖，80 點' })
    opened = true
    balance = 200
    await userEvent.click(button)
    const dialog = await screen.findByRole('alertdialog', { name: '點數不足' })
    release()
    await waitFor(() => expect(screen.getByText('目前餘額：200 點')).toBeInTheDocument())
    expect(dialog).toHaveAccessibleName('點數不足')
    expect(within(dialog).queryByRole('button', { name: '解鎖' })).not.toBeInTheDocument()
    await userEvent.click(within(dialog).getByRole('button', { name: '知道了' }))
    expect(posted).toEqual([])
  })

  for (const [label, after, message] of [
    ['removed', [], '此部件已停止兌換。'],
    ['already owned', [{ ...part, owned: true }], '你已經擁有這個部件。'],
  ] as const) {
    it(`explains in the dialog when the part was ${label} after it opened`, async () => {
      let parts: object[] = [part]
      server.use(
        http.get('/api/parts', () => HttpResponse.json(parts)),
        http.get('/api/points', () => HttpResponse.json({ balance: 50 })),
      )
      renderApp(null, { route: '/parts' })
      const button = await screen.findByRole('button', { name: '解鎖，30 點' })
      parts = [...after]
      await userEvent.click(button)
      const dialog = await screen.findByRole('alertdialog', { name: '無法解鎖' })
      expect(within(dialog).getByText(message)).toBeInTheDocument()
      expect(within(dialog).queryByRole('button', { name: '解鎖' })).not.toBeInTheDocument()
    })
  }

  it('explains missing points in a dialog with only an acknowledge button', async () => {
    const posted: string[] = []
    server.use(
      http.get('/api/parts', () => HttpResponse.json([{ ...part, price: 80 }])),
      http.get('/api/points', () => HttpResponse.json({ balance: 50 })),
      http.post('/api/parts/synthetic/purchase', () => { posted.push('x'); return HttpResponse.json({ ...part, owned: true }) }),
    )
    renderApp(null, { route: '/parts' })
    await userEvent.click(await screen.findByRole('button', { name: '解鎖，80 點' }))
    const dialog = await screen.findByRole('alertdialog', { name: '點數不足' })
    expect(await within(dialog).findByText('解鎖「測試部件」需要 80 點，目前有 50 點，還差 30 點。')).toBeInTheDocument()
    expect(within(dialog).queryByRole('button', { name: '取消' })).not.toBeInTheDocument()
    await userEvent.click(within(dialog).getByRole('button', { name: '知道了' }))
    await waitFor(() => expect(screen.queryByRole('alertdialog')).not.toBeInTheDocument())
    expect(posted).toEqual([])
  })

  it('returns focus to the card after a successful unlock', async () => {
    let owned = false
    server.use(
      http.get('/api/parts', () => HttpResponse.json([{ ...part, owned }])),
      http.get('/api/points', () => HttpResponse.json({ balance: owned ? 20 : 50 })),
      http.post('/api/parts/synthetic/purchase', () => { owned = true; return HttpResponse.json({ ...part, owned }) }),
    )
    renderApp(null, { route: '/parts' })
    await unlock()
    await screen.findByText('已擁有')
    await waitFor(() => expect(screen.getByRole('heading', { name: '測試部件' }).closest('section')).toHaveFocus())
  })

  it('explains in the dialog when the price rose after it opened, without a negative balance', async () => {
    let price = part.price
    server.use(
      http.get('/api/parts', () => HttpResponse.json([{ ...part, price }])),
      http.get('/api/points', () => HttpResponse.json({ balance: 50 })),
    )
    renderApp(null, { route: '/parts' })
    const button = await screen.findByRole('button', { name: '解鎖，30 點' })
    price = 80
    await userEvent.click(button)
    const dialog = await screen.findByRole('alertdialog', { name: '點數不足' })
    expect(await within(dialog).findByText('價格已變更為 80 點。解鎖「測試部件」需要 80 點，目前有 50 點，還差 30 點。')).toBeInTheDocument()
    expect(within(dialog).queryByRole('button', { name: '解鎖' })).not.toBeInTheDocument()
    expect(within(dialog).queryByText(/餘額/)).not.toBeInTheDocument()
  })

  it('asks for confirmation with the balance change before spending points', async () => {
    const posted: string[] = []
    server.use(
      http.get('/api/parts', () => HttpResponse.json([part])),
      http.get('/api/points', () => HttpResponse.json({ balance: 50 })),
      http.post('/api/parts/synthetic/purchase', () => { posted.push('x'); return HttpResponse.json({ ...part, owned: true }) }),
    )
    renderApp(null, { route: '/parts' })
    await userEvent.click(await screen.findByRole('button', { name: '解鎖，30 點' }))
    const dialog = await screen.findByRole('alertdialog', { name: '解鎖「測試部件」？' })
    expect(within(dialog).getByText('餘額 50 → 20 點')).toBeInTheDocument()
    await userEvent.click(within(dialog).getByRole('button', { name: '取消' }))
    expect(posted).toEqual([])
    await userEvent.click(screen.getByRole('button', { name: '解鎖，30 點' }))
    await userEvent.click(within(await screen.findByRole('alertdialog')).getByRole('button', { name: '解鎖' }))
    await waitFor(() => expect(posted).toEqual(['x']))
  })
  it('shows an empty state when no parts are configured', async () => {
    server.use(http.get('/api/parts', () => HttpResponse.json([])), http.get('/api/points', () => HttpResponse.json({ balance: 0 })))
    renderApp(null, { route: '/parts' })
    expect(await screen.findByText('目前沒有可兌換的部件。')).toBeInTheDocument()
  })
  it('purchases a part and refreshes ownership', async () => {
    let owned = false
    server.use(
      http.get('/api/parts', () => HttpResponse.json([{ ...part, owned }])),
      http.get('/api/points', () => HttpResponse.json({ balance: owned ? 20 : 50 })),
      http.post('/api/parts/synthetic/purchase', () => { owned = true; return HttpResponse.json({ ...part, owned }) }),
    )
    renderApp(null, { route: '/parts' })
    expect(await screen.findByText('測試部件')).toBeInTheDocument()
    await unlock()
    expect(await screen.findByText('已擁有')).toBeInTheDocument()
    expect(await screen.findByText('目前餘額：20 點')).toBeInTheDocument()
    expect(await within(screen.getByRole('banner')).findByText('20', { exact: true })).toBeInTheDocument()
  })
  it('disables purchase until the catalog refreshes ownership', async () => {
    let owned = false
    let refreshing = false
    let finishRefresh = () => {}
    const refresh = new Promise<void>((resolve) => { finishRefresh = resolve })
    server.use(
      http.get('/api/parts', async () => {
        if (owned) {
          refreshing = true
          await refresh
        }
        return HttpResponse.json([{ ...part, owned }])
      }),
      http.get('/api/points', () => HttpResponse.json({ balance: owned ? 70 : 100 })),
      http.post('/api/parts/synthetic/purchase', () => {
        owned = true
        return HttpResponse.json({ ...part, owned })
      }),
    )
    renderApp(null, { route: '/parts' })
    await unlock()
    try {
      await waitFor(() => expect(refreshing).toBe(true))
      expect(screen.getByRole('button', { name: UNLOCK })).toBeDisabled()
    } finally {
      finishRefresh()
    }
    expect(await screen.findByText('已擁有')).toBeInTheDocument()
  })
  it('disables purchase while the balance refreshes after a purchase', async () => {
    let owned = false
    let balanceRefreshing = false
    let finishBalance = () => {}
    const balanceRefresh = new Promise<void>((resolve) => { finishBalance = resolve })
    const other = { ...part, id: 'other', name_zh_tw: '其他部件', owned: false }
    server.use(
      http.get('/api/parts', () => HttpResponse.json([{ ...part, owned }, other])),
      http.get('/api/points', async () => {
        if (owned) {
          balanceRefreshing = true
          await balanceRefresh
        }
        return HttpResponse.json({ balance: owned ? 20 : 50 })
      }),
      http.post('/api/parts/synthetic/purchase', () => {
        owned = true
        return HttpResponse.json({ ...part, owned })
      }),
    )
    renderApp(null, { route: '/parts' })
    await unlock()
    try {
      await waitFor(() => expect(balanceRefreshing).toBe(true))
      expect(await screen.findByText('已擁有')).toBeInTheDocument()
      const otherSection = screen.getByRole('heading', { name: '其他部件' }).closest('section') as HTMLElement
      expect(within(otherSection).getByRole('button', { name: UNLOCK })).toBeDisabled()
    } finally {
      finishBalance()
    }
  })
  it('disables purchase when the catalog refresh fails after a purchase', async () => {
    let owned = false
    let failRefresh = false
    server.use(
      http.get('/api/parts', () => {
        if (failRefresh) return HttpResponse.json({ error: { code: 'internal', request_id: 'r1' } }, { status: 500 })
        return HttpResponse.json([{ ...part, owned }])
      }),
      http.get('/api/points', () => HttpResponse.json({ balance: owned ? 70 : 100 })),
      http.post('/api/parts/synthetic/purchase', () => {
        owned = true
        failRefresh = true
        return HttpResponse.json({ ...part, owned })
      }),
    )
    renderApp(null, { route: '/parts' })
    await unlock()
    expect(await screen.findByRole('button', { name: /重試|retry/i })).toBeInTheDocument()
    expect(screen.getByRole('button', { name: UNLOCK })).toBeDisabled()
    failRefresh = false
    await userEvent.click(screen.getByRole('button', { name: '重試' }))
    expect(await screen.findByText('已擁有')).toBeInTheDocument()
    expect(screen.queryByRole('button', { name: UNLOCK })).not.toBeInTheDocument()
  })
  it('shows an actionable error when points are insufficient', async () => {
    server.use(
      http.get('/api/parts', () => HttpResponse.json([part])),
      http.get('/api/points', () => HttpResponse.json({ balance: 50 })),
      http.post('/api/parts/synthetic/purchase', () => HttpResponse.json({ error: { code: 'insufficient_points', request_id: 't' } }, { status: 409 })),
    )
    renderApp(null, { route: '/parts' })
    await unlock()
    await waitFor(() => expect(toastText()).toContain('點數不足，無法解鎖。'))
  })

  it('reports purchase results in a toast and hides the request id for an expected failure', async () => {
    server.use(
      http.get('/api/parts', () => HttpResponse.json([part])),
      http.get('/api/points', () => HttpResponse.json({ balance: 50 })),
      http.post('/api/parts/synthetic/purchase', () =>
        HttpResponse.json({ error: { code: 'insufficient_points', request_id: 'expected-id' } }, { status: 409 })),
    )
    renderApp(null, { route: '/parts' })
    await unlock()
    await waitFor(() => expect(toastText()).toContain('點數不足，無法解鎖。'))
    expect(screen.queryByText(/expected-id/)).not.toBeInTheDocument()
    expect(screen.getByRole('alert')).toHaveTextContent('點數不足，無法解鎖。')
    expect(document.querySelector('.vedute-alert')).not.toBeInTheDocument()
  })

  it('reports a successful purchase in a toast instead of a lasting alert', async () => {
    server.use(
      http.get('/api/parts', () => HttpResponse.json([part])),
      http.get('/api/points', () => HttpResponse.json({ balance: 50 })),
      http.post('/api/parts/synthetic/purchase', () => HttpResponse.json({ ...part, owned: true })),
    )
    renderApp(null, { route: '/parts' })
    await unlock()
    await waitFor(() => expect(toastText()).toContain('已使用 30 點解鎖「測試部件」。'))
    expect(screen.getAllByRole('status').some((node) => node.textContent === '已使用 30 點解鎖「測試部件」。')).toBe(true)
    expect(document.querySelector('.vedute-alert')).not.toBeInTheDocument()
  })

  it('keeps the request id for an unexpected purchase failure', async () => {
    server.use(
      http.get('/api/parts', () => HttpResponse.json([part])),
      http.get('/api/points', () => HttpResponse.json({ balance: 50 })),
      http.post('/api/parts/synthetic/purchase', () => HttpResponse.json({ error: { code: 'internal', request_id: 'server-id' } }, { status: 500 })),
    )
    renderApp(null, { route: '/parts' })
    await unlock()
    await waitFor(() => expect(toastText()).toContain('server-id'))
  })

  it('shows a Vedute skeleton and the available and disabled catalog states', async () => {
    let finish = () => {}
    const pending = new Promise<void>((resolve) => { finish = resolve })
    server.use(http.get('/api/parts', async () => {
      await pending
      return HttpResponse.json([part, { ...part, id: 'straw_hat', name_zh_tw: '停用部件', enabled: false }])
    }), http.get('/api/points', () => HttpResponse.json({ balance: 50 })))
    renderApp(null, { route: '/parts' })
    try {
      await screen.findByRole('heading', { name: '商店' })
      expect(screen.getAllByText('載入中…').length).toBeGreaterThan(0)
      expect(document.querySelector('main [aria-busy="true"] [data-slot="skeleton"]')).toBeInTheDocument()
    } finally {
      finish()
    }
    expect(await screen.findByRole('button', { name: '解鎖，30 點' })).toBeInTheDocument()
    expect(screen.getAllByText('已停止兌換').length).toBeGreaterThan(0)
    expect(screen.getAllByRole('button', { name: UNLOCK })).toHaveLength(1)
  })

  it('explains why a part that was just disabled cannot be purchased', async () => {
    let disabled = false
    server.use(
      http.get('/api/parts', () => HttpResponse.json(disabled ? [] : [part])),
      http.get('/api/points', () => HttpResponse.json({ balance: 50 })),
      http.post('/api/parts/synthetic/purchase', () => {
        disabled = true
        return HttpResponse.json({ error: { code: 'not_found', request_id: 'disabled' } }, { status: 404 })
      }),
    )
    renderApp(null, { route: '/parts' })
    await unlock()
    await waitFor(() => expect(toastText()).toContain('此部件已停止兌換。'))
    expect(await screen.findByText('目前沒有可兌換的部件。')).toBeInTheDocument()
    expect(screen.queryByText('已擁有')).not.toBeInTheDocument()
  })

  it('sends the price shown in the dialog, including one that changed after it opened', async () => {
    let price = 30
    const bodies: unknown[] = []
    server.use(
      http.get('/api/parts', () => HttpResponse.json([{ ...part, price }])),
      http.get('/api/points', () => HttpResponse.json({ balance: 50 })),
      http.post('/api/parts/synthetic/purchase', async ({ request }) => {
        bodies.push(await request.json())
        return HttpResponse.json({ ...part, price, owned: true })
      }),
    )
    renderApp(null, { route: '/parts' })
    const button = await screen.findByRole('button', { name: '解鎖，30 點' })
    price = 45
    await userEvent.click(button)
    const dialog = await screen.findByRole('alertdialog')
    expect(await within(dialog).findByText(/價格已變更為 45 點。使用 45 點/)).toBeInTheDocument()
    const confirm = within(dialog).getByRole('button', { name: '解鎖' })
    await waitFor(() => expect(confirm).toBeEnabled())
    await userEvent.click(confirm)
    await waitFor(() => expect(bodies).toEqual([{ expected_price: 45 }]))
  })

  it.each([45, 0])('requires reconfirmation when the price changes from 30 to %i points', async (newPrice) => {
    let price = 30
    let balance = 50
    const bodies: unknown[] = []
    server.use(
      http.get('/api/parts', () => HttpResponse.json([{ ...part, price }])),
      http.get('/api/points', () => HttpResponse.json({ balance })),
      http.post('/api/parts/synthetic/purchase', async ({ request }) => {
        bodies.push(await request.json())
        if (bodies.length > 1) return HttpResponse.json({ ...part, price, owned: true })
        price = newPrice
        balance = 60
        return HttpResponse.json({ error: { code: 'price_changed', request_id: 'changed' } }, { status: 409 })
      }),
    )
    renderApp(null, { route: '/parts' })
    await unlock()
    await waitFor(() => expect(toastText()).toContain(`價格已變更為 ${newPrice} 點。`))
    expect(toastText()).not.toContain('changed')
    expect(await screen.findByRole('button', { name: `解鎖，${newPrice} 點` })).toBeInTheDocument()
    expect(await screen.findByText('目前餘額：60 點')).toBeInTheDocument()
    await waitFor(() => expect(screen.queryByRole('alertdialog')).not.toBeInTheDocument())
    expect(bodies).toEqual([{ expected_price: 30 }])

    await unlock()
    await waitFor(() => expect(bodies).toEqual([{ expected_price: 30 }, { expected_price: newPrice }]))
  })

  it.each(['missing part', 'catalog error'])('falls back to a general price change message on %s', async (scenario) => {
    let fail = false
    server.use(
      http.get('/api/parts', () => {
        if (!fail) return HttpResponse.json([part])
        if (scenario === 'missing part') return HttpResponse.json([])
        return HttpResponse.json({ error: { code: 'internal', request_id: 'parts' } }, { status: 500 })
      }),
      http.get('/api/points', () => HttpResponse.json({ balance: 50 })),
      http.post('/api/parts/synthetic/purchase', () => {
        fail = true
        return HttpResponse.json({ error: { code: 'price_changed', request_id: 'changed' } }, { status: 409 })
      }),
    )
    renderApp(null, { route: '/parts' })
    await unlock()
    await waitFor(() => expect(toastText()).toContain('部件價格已變更，請用新價格重新確認。'))
  })

  it('explains the new price when a price increase causes insufficient points', async () => {
    let price = part.price
    server.use(
      http.get('/api/parts', () => HttpResponse.json([{ ...part, price }])),
      http.get('/api/points', () => HttpResponse.json({ balance: 50 })),
      http.post('/api/parts/synthetic/purchase', () => {
        price = 60
        return HttpResponse.json({ error: { code: 'insufficient_points', request_id: 'price' } }, { status: 409 })
      }),
    )
    renderApp(null, { route: '/parts' })
    await unlock()
    await waitFor(() => expect(toastText()).toContain('價格已變更為 60 點，目前點數不足。'))
    expect(screen.getByText('60 點')).toBeInTheDocument()
    expect(screen.queryByText('已擁有')).not.toBeInTheDocument()
  })
})

describe('part catalog', () => {
  const robe = { ...part, id: 'robe_classic', category: 'clothes', sort_order: 1, name_zh_tw: '古典長袍', price: 0, owned: true }
  const suit = { ...part, id: 'top_06', category: 'clothes', sort_order: 3, name_zh_tw: '休閒西裝' }
  const boots = { ...part, id: 'boots', category: 'shoes', sort_order: 3, name_zh_tw: '長靴' }
  const card = (name: string) => within(screen.getByRole('region', { name }))

  beforeEach(() => {
    vi.clearAllMocks()
    loadView.mockResolvedValue({ createView: () => view })
    mockMe(makeMe({ student: true }))
    server.use(
      http.get('/api/parts', () => HttpResponse.json([robe, suit, boots, part])),
      http.get('/api/points', () => HttpResponse.json({ balance: 50 })),
    )
  })

  it('groups parts by category and shows the picture of each part', async () => {
    renderApp(null, { route: '/parts' })
    const tabs = await screen.findAllByRole('tab')
    expect(tabs.map((tab) => tab.textContent)).toEqual(['衣服', '鞋子', '帽子'])
    expect(tabs[0]).toHaveAttribute('aria-selected', 'true')
    expect(screen.getAllByRole('heading', { level: 3 }).map((name) => name.textContent)).toEqual(['古典長袍', '休閒西裝'])
    expect(screen.getByRole('region', { name: '休閒西裝' }).querySelector('img')).toHaveAttribute('src', expect.stringContaining('top_06'))
    expect(card('古典長袍').getByText('已擁有')).toBeInTheDocument()

    await userEvent.click(screen.getByRole('tab', { name: '鞋子' }))
    expect(screen.getAllByRole('heading', { level: 3 }).map((name) => name.textContent)).toEqual(['長靴'])
  })

  it('sells a part this version cannot draw without a picture or a fitting', async () => {
    renderApp(null, { route: '/parts' })
    await userEvent.click(await screen.findByRole('tab', { name: '帽子' }))
    expect(screen.getByRole('region', { name: '測試部件' }).querySelector('img')).not.toBeInTheDocument()
    expect(card('測試部件').queryByRole('button', { name: '試穿' })).not.toBeInTheDocument()
    expect(card('測試部件').getByRole('button', { name: '解鎖，30 點' })).toBeEnabled()
  })

  it('hides a retired part this version cannot draw but keeps retired parts it can', async () => {
    const old = { ...part, id: 'old_part', category: 'accessory', sort_order: 1001, name_zh_tw: '舊部件', enabled: false, owned: true }
    const shades = { ...part, id: 'sunglasses', category: 'accessory', sort_order: 2, name_zh_tw: '太陽眼鏡', enabled: false, owned: true }
    server.use(http.get('/api/parts', () => HttpResponse.json([robe, old, shades])))
    renderApp(null, { route: '/parts' })
    await userEvent.click(await screen.findByRole('tab', { name: '配件' }))
    expect(screen.getAllByRole('heading', { level: 3 }).map((name) => name.textContent)).toEqual(['太陽眼鏡'])
    expect(screen.queryByText('舊部件')).not.toBeInTheDocument()
    expect(card('太陽眼鏡').getByText('已擁有')).toBeInTheDocument()
    expect(card('太陽眼鏡').getByRole('button', { name: '試穿' })).toBeInTheDocument()
  })

  it('shows the empty state instead of a tab when only undrawable retired parts are left', async () => {
    const old = { ...part, id: 'old_part', category: 'accessory', sort_order: 1001, name_zh_tw: '舊部件', enabled: false, owned: true }
    server.use(http.get('/api/parts', () => HttpResponse.json([old])))
    renderApp(null, { route: '/parts' })
    expect(await screen.findByText('目前沒有可兌換的部件。')).toBeInTheDocument()
    expect(screen.queryByRole('tab')).not.toBeInTheDocument()
    expect(screen.queryByText('舊部件')).not.toBeInTheDocument()
  })

  it('loads the 3D figure only for a fitting and combines parts of different categories', async () => {
    renderApp(null, { route: '/parts' })
    await screen.findByRole('region', { name: '休閒西裝' })
    // The picture stands in the same frame as the 3D figure, so a fitting changes only the figure.
    expect(screen.getByRole('img', { name: '蘇格拉底預設造型' }).closest('.vedute-companion')).toBeInTheDocument()
    expect(loadView).not.toHaveBeenCalled()

    await userEvent.click(card('休閒西裝').getByRole('button', { name: '試穿' }))
    expect(await screen.findByRole('slider', { name: /蘇格拉底/ })).toBeInTheDocument()
    expect(card('休閒西裝').getByRole('button', { name: '卸下' })).toBeInTheDocument()
    await userEvent.click(screen.getByRole('tab', { name: '鞋子' }))
    await userEvent.click(card('長靴').getByRole('button', { name: '試穿' }))
    expect(view.equip).toHaveBeenLastCalledWith({ clothes: 'top_06', shoes: 'boots', accessory: null, hat: null })
    expect(screen.getByText('試穿中：休閒西裝和長靴')).toBeInTheDocument()

    await userEvent.click(card('長靴').getByRole('button', { name: '卸下' }))
    expect(view.equip).toHaveBeenLastCalledWith({ clothes: 'top_06', shoes: 'sandals', accessory: null, hat: null })
    await userEvent.click(screen.getByRole('button', { name: '結束試穿' }))
    expect(screen.queryByRole('slider')).not.toBeInTheDocument()
    expect(screen.getByRole('img', { name: '蘇格拉底預設造型' })).toBeInTheDocument()
    // The pressed button is gone; focus stays at the figure instead of falling back to the page.
    expect(document.activeElement).toContainElement(screen.getByRole('img', { name: '蘇格拉底預設造型' }))
    expect(document.body).not.toHaveFocus()
  })

  it('celebrates only an unlock the server confirmed', async () => {
    let refuse = true
    let owned = false
    server.use(
      http.get('/api/parts', () => HttpResponse.json([robe, { ...suit, owned }, boots])),
      http.post('/api/parts/top_06/purchase', () => {
        if (refuse) return HttpResponse.json({ error: { code: 'internal', request_id: 'r' } }, { status: 500 })
        owned = true
        return HttpResponse.json({ ...suit, owned })
      }),
    )
    renderApp(null, { route: '/parts' })
    await unlock()
    await waitFor(() => expect(toastText()).not.toBe(''))
    expect(document.querySelector('[data-unlocked], .vedute-points-spent')).not.toBeInTheDocument()
    refuse = false
    await unlock()
    await waitFor(() => expect(screen.getByRole('region', { name: '休閒西裝' })).toHaveAttribute('data-unlocked'))
    expect(document.querySelector('.vedute-points-spent')).toHaveTextContent('−30')
    expect(document.querySelectorAll('[data-unlocked]')).toHaveLength(1)

    // Coming back to the tab must not play the effect again.
    await userEvent.click(screen.getByRole('tab', { name: '鞋子' }))
    await userEvent.click(screen.getByRole('tab', { name: '衣服' }))
    expect(screen.getByRole('region', { name: '休閒西裝' })).not.toHaveAttribute('data-unlocked')
  })
})

describe('part settings', () => {
  it('allows the administrator to update price and availability', async () => {
    mockMe(makeMe({ admin: true }))
    server.use(
      http.get('/api/admin/parts', () => HttpResponse.json([part])),
      http.patch('/api/admin/parts/synthetic', async ({ request }) => {
        expect(await request.json()).toEqual({ price: 12, enabled: false })
        return HttpResponse.json({ ...part, price: 12, enabled: false })
      }),
    )
    renderApp(null, { route: '/admin/parts' })
    const price = await screen.findByLabelText('價格')
    await userEvent.clear(price); await userEvent.type(price, '12')
    await userEvent.click(screen.getByRole('checkbox', { name: '啟用' }))
    await userEvent.click(screen.getByRole('button', { name: '儲存' }))
    expect(await findToast('設定已儲存。')).toBeInTheDocument()
  })
})
