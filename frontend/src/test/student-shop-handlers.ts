import { http, HttpResponse } from 'msw'

export const STUDENT_SHOP_SCENARIO = 'socrates:e2e-student-shop'
const PURCHASED = 'socrates:e2e-shop-purchased'
const part = {
  id: 'synthetic-brooch',
  name_zh_tw: '青銅胸針',
  name_en: 'Bronze brooch',
  name_es: 'Broche de bronce',
  price: 30,
  enabled: true,
  owned: false,
}

const scenario = () => sessionStorage.getItem(STUDENT_SHOP_SCENARIO)
const purchased = () => sessionStorage.getItem(PURCHASED) === 'yes'

export const studentShopHandlers = [
  http.get('/api/parts', () => {
    const current = scenario()
    if (!current) return
    if (current === 'error') {
      return HttpResponse.json({ error: { code: 'internal', request_id: 'e2e-shop' } }, { status: 500 })
    }
    if (current === 'empty') return HttpResponse.json([])
    return HttpResponse.json([
      { ...part, owned: purchased() },
      { ...part, id: 'synthetic-sash', name_zh_tw: '布織腰帶', name_en: 'Woven sash', name_es: 'Fajín tejido', price: 15, owned: true },
      { ...part, id: 'synthetic-circlet', name_zh_tw: '銀色頭環', name_en: 'Silver circlet', name_es: 'Diadema de plata', price: 45, enabled: false, owned: true },
    ])
  }),
  http.get('/api/points', () => {
    const current = scenario()
    if (!current) return
    return HttpResponse.json({ balance: current === 'insufficient' ? 10 : purchased() ? 98 : 128 })
  }),
  http.post('/api/parts/synthetic-brooch/purchase', () => {
    const current = scenario()
    if (!current) return
    if (current === 'insufficient' || purchased()) {
      return HttpResponse.json({
        error: { code: purchased() ? 'part_owned' : 'insufficient_points', request_id: 'e2e-shop-purchase' },
      }, { status: 409 })
    }
    sessionStorage.setItem(PURCHASED, 'yes')
    return HttpResponse.json({ ...part, owned: true })
  }),
]
