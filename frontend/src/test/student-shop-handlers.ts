import { http, HttpResponse } from 'msw'

export const STUDENT_SHOP_SCENARIO = 'socrates:e2e-student-shop'
const PURCHASED = 'socrates:e2e-shop-purchased'
const REPRICED = 'socrates:e2e-shop-repriced'
type Row = [category: string, id: string, zh: string, en: string, es: string]
const ROWS: Row[] = [
  ['clothes', 'robe_classic', '古典長袍', 'Classical robe', 'Túnica clásica'],
  ['clothes', 'robe_trim', '金邊禮袍', 'Gold-trimmed robe', 'Túnica con ribete dorado'],
  ['clothes', 'top_06', '休閒西裝', 'Casual suit', 'Traje informal'],
  ['shoes', 'sandals', '涼鞋', 'Sandals', 'Sandalias'],
  ['shoes', 'sneakers', '運動鞋', 'Sneakers', 'Zapatillas deportivas'],
  ['shoes', 'boots', '長靴', 'Tall boots', 'Botas altas'],
  ['accessory', 'round', '復古圓框眼鏡', 'Vintage round glasses', 'Gafas redondas retro'],
  ['accessory', 'sunglasses', '經典墨鏡', 'Classic sunglasses', 'Gafas de sol clásicas'],
  ['accessory', 'hoop', '圓圈耳環', 'Hoop earrings', 'Pendientes de aro'],
  ['hat', 'olive_wreath', '橄欖枝頭冠', 'Olive wreath', 'Corona de olivo'],
  ['hat', 'mortarboard', '學士帽', 'Graduation cap', 'Birrete'],
  ['hat', 'straw_hat', '草帽', 'Straw hat', 'Sombrero de paja'],
]
const PARTS = ROWS.map(([category, id, name_zh_tw, name_en, name_es], index) => {
  const sort_order = (index % 3) + 1
  const free = sort_order === 1
  return { id, category, sort_order, name_zh_tw, name_en, name_es, price: free ? 0 : 30, enabled: true, owned: free }
})
const part = PARTS[1]!

const scenario = () => sessionStorage.getItem(STUDENT_SHOP_SCENARIO)
const purchased = () => sessionStorage.getItem(PURCHASED) === 'yes'
const price = () => sessionStorage.getItem(REPRICED) === 'yes' ? 45 : part.price

export const studentShopHandlers = [
  http.get('/api/parts', () => {
    const current = scenario()
    if (!current) return
    if (current === 'error') {
      return HttpResponse.json({ error: { code: 'internal', request_id: 'e2e-shop' } }, { status: 500 })
    }
    if (current === 'empty') return HttpResponse.json([])
    return HttpResponse.json(PARTS.map((row) => {
      if (row.id === part.id) return { ...row, price: price(), owned: purchased() }
      // 已停用但學生先前買過
      if (row.id === 'top_06') return { ...row, enabled: false, owned: true }
      return row
    }))
  }),
  http.get('/api/points', () => {
    const current = scenario()
    if (!current) return
    return HttpResponse.json({ balance: current === 'insufficient' ? 10 : purchased() ? 128 - price() : 128 })
  }),
  http.post('/api/parts/robe_trim/purchase', async ({ request }) => {
    const current = scenario()
    if (!current) return
    if (current === 'insufficient' || purchased()) {
      return HttpResponse.json({
        error: { code: purchased() ? 'part_owned' : 'insufficient_points', request_id: 'e2e-shop-purchase' },
      }, { status: 409 })
    }
    // 學生按下解鎖前一刻，管理者把價格改成 45 點。
    if (current === 'price-changed') sessionStorage.setItem(REPRICED, 'yes')
    const { expected_price } = await request.json() as { expected_price: number }
    if (expected_price !== price()) {
      return HttpResponse.json({ error: { code: 'price_changed', request_id: 'e2e-shop-purchase' } }, { status: 409 })
    }
    sessionStorage.setItem(PURCHASED, 'yes')
    return HttpResponse.json({ ...part, price: price(), owned: true })
  }),
]
