import { http, HttpResponse } from 'msw'

export const STUDENT_SHOP_SCENARIO = 'socrates:e2e-student-shop'
const PURCHASED = 'socrates:e2e-shop-purchased'
const REPRICED = 'socrates:e2e-shop-repriced'
const SAVED = 'socrates:e2e-outfits'
type Outfit = { number: number; active: boolean; clothes: string | null; shoes: string | null; accessory: string | null; hat: string | null }
type Row = [category: string, sort_order: number, id: string, zh: string, en: string, es: string]
const ROWS: Row[] = [
  ['clothes', 1, 'robe_classic', '古典長袍', 'Classical robe', 'Túnica clásica'],
  ['clothes', 2, 'robe_trim', '金邊禮袍', 'Gold-trimmed robe', 'Túnica con ribete dorado'],
  ['clothes', 3, 'top_06', '休閒西裝', 'Casual suit', 'Traje informal'],
  ['clothes', 21, 'doctor_coat', '醫師袍', "Doctor's coat", 'Bata de médico'],
  ['clothes', 22, 'santa_suit', '聖誕裝', 'Santa suit', 'Traje de Papá Noel'],
  ['shoes', 1, 'sandals', '涼鞋', 'Sandals', 'Sandalias'],
  ['shoes', 2, 'sneakers', '運動鞋', 'Sneakers', 'Zapatillas deportivas'],
  ['shoes', 3, 'boots', '長靴', 'Tall boots', 'Botas altas'],
  ['shoes', 21, 'doctor_shoes', '黑色醫師鞋', "Doctor's shoes", 'Zapatos de médico'],
  ['shoes', 22, 'santa_boots', '聖誕靴', 'Santa boots', 'Botas de Papá Noel'],
  ['accessory', 1, 'round', '復古圓框眼鏡', 'Vintage round glasses', 'Gafas redondas retro'],
  ['accessory', 2, 'sunglasses', '經典墨鏡', 'Classic sunglasses', 'Gafas de sol clásicas'],
  ['accessory', 3, 'hoop', '圓圈耳環', 'Hoop earrings', 'Pendientes de aro'],
  ['accessory', 21, 'face_mask', '口罩', 'Face mask', 'Mascarilla'],
  ['hat', 1, 'olive_wreath', '橄欖枝頭冠', 'Olive wreath', 'Corona de olivo'],
  ['hat', 2, 'mortarboard', '學士帽', 'Graduation cap', 'Birrete'],
  ['hat', 3, 'straw_hat', '草帽', 'Straw hat', 'Sombrero de paja'],
  ['hat', 21, 'santa_hat', '聖誕帽', 'Santa hat', 'Gorro de Papá Noel'],
]
const PARTS = ROWS.map(([category, sort_order, id, name_zh_tw, name_en, name_es]) => {
  const free = sort_order === 1
  return { id, category, sort_order, name_zh_tw, name_en, name_es, price: free ? 0 : 30, enabled: true, owned: free }
})
const part = PARTS[1]!

const scenario = () => sessionStorage.getItem(STUDENT_SHOP_SCENARIO)
const purchased = () => sessionStorage.getItem(PURCHASED) === 'yes'
const price = () => sessionStorage.getItem(REPRICED) === 'yes' ? 45 : part.price

function outfits(): Outfit[] {
  const saved = sessionStorage.getItem(SAVED)
  if (saved) return JSON.parse(saved) as Outfit[]
  return [
    { number: 1, active: true, clothes: 'robe_classic', shoes: 'sandals', accessory: 'round', hat: 'olive_wreath' },
    { number: 2, active: false, clothes: 'robe_classic', shoes: 'sandals', accessory: null, hat: null },
    { number: 3, active: false, clothes: 'robe_classic', shoes: 'sandals', accessory: null, hat: null },
  ]
}

export const studentShopHandlers = [
  http.get('/api/outfits', () => {
    const current = scenario()
    if (!current) return
    if (current === 'outfits-error') {
      return HttpResponse.json({ error: { code: 'internal', request_id: 'e2e-outfits' } }, { status: 500 })
    }
    return HttpResponse.json(outfits())
  }),
  http.put('/api/outfits/:number', async ({ params, request }) => {
    const current = scenario()
    if (!current) return
    if (current === 'save-error') {
      return HttpResponse.json({ error: { code: 'internal', request_id: 'e2e-outfit-save' } }, { status: 500 })
    }
    const number = Number(params.number)
    const outfit = { number, active: true, ...await request.json() as Omit<Outfit, 'number' | 'active'> }
    sessionStorage.setItem(SAVED, JSON.stringify(outfits().map((other) => other.number === number ? outfit : { ...other, active: false })))
    return HttpResponse.json(outfit)
  }),
  http.put('/api/outfits/:number/active', ({ params }) => {
    const current = scenario()
    if (!current) return
    if (current === 'save-error') {
      return HttpResponse.json({ error: { code: 'internal', request_id: 'e2e-outfit-active' } }, { status: 500 })
    }
    sessionStorage.setItem(SAVED, JSON.stringify(outfits().map((other) => ({ ...other, active: other.number === Number(params.number) }))))
    return new HttpResponse(null, { status: 204 })
  }),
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
