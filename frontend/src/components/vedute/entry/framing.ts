import { above, type Shot } from './camera'
import type { Mode } from './layout'

/** height 是畫布的高；visible 是手機網址列還在時看得到的高；formTop 是直放時表單的上緣 */
export type Screen = { width: number; height: number; visible: number; mode: Mode; formTop: number }
type Circle = { x: number; y: number; r: number }
export type Framing = {
  /** 平面圖 10 格在開場時佔多少像素 */
  unit: number
  /** 開場的句點多大 */
  dot: number
  map: Shot
  /** 開場時他多高（世界座標） */
  tall: number
  near: Circle; far: Circle; full: Circle; end: Circle
  /** 登入時地圖的中心與寬 */
  sheet: { x: number; y: number; width: number }
  rim: number
}

const clamp = (low: number, high: number, value: number) => Math.max(low, Math.min(high, value))
/** 一單位要佔 unit 像素，鏡頭（fov 30）要多遠 */
const distance = (height: number, unit: number) => height / (2 * Math.tan(Math.PI / 12) * unit)

/** 直放手機的表單從哪裡開始：地圖和畫面同寬，和頁首留一小段空間，其餘的高度都留給表單 */
export const phoneForm = (width: number) => width * 0.59 + 132

/** 句點、地圖與鏡頭在各種版面的位置 */
export function framing({ width: W, height: H, visible, mode, formTop }: Screen): Framing {
  const over = Math.hypot(W, H) // 比畫面還大的圓
  // 開場的地圖照網址列還在時的高度放，最下面的南柱廊（中心往下約 6 單位）留在畫面裡
  const lift = (part: number, unit: number) => 0.5 - Math.min(visible * part, visible - unit * 6 - 24) / H
  if (mode === 'desk' || mode === 'low') {
    const low = mode === 'low'
    const unit = Math.min(W * 0.0275, visible * 0.044)
    const r = low ? visible * 0.4 : Math.min(visible * 0.36, W * 0.245)
    // 寬螢幕：和表單保持固定間距（entry.css 的 .entry-login 用同一組數字）
    const x = low ? Math.min(W * 0.045 + r + 8, W * 0.445 - r) : W >= 1280 ? W / 2 - 271 : W * 0.31
    const y = visible * (low ? 0.565 : 0.53)
    return {
      unit, dot: visible * (low ? 0.074 : 0.088), map: above(distance(H, unit), 57, { ox: 0.2, oy: lift(0.73, unit) }), tall: 2.5,
      near: { x: W * 0.72, y: H * 0.56, r: H * (low ? 0.32 : 0.26) }, far: { x: W * 0.72, y: H * 0.54, r: H * 0.4 }, full: { x: W * 0.6, y: H * 0.52, r: over },
      end: { x, y, r }, sheet: { x, y, width: r * 1.95 }, rim: low ? 6 : 9,
    }
  }
  if (mode === 'phone') { // 句點放大到超出畫面兩側，像從頁首垂下來的一輪；表單接在弧線下面
    const unit = W * 0.049, top = 212, far = Math.min(W * 0.46, 260), near = W * 0.4, bottom = formTop - 14
    const sheet = clamp(W * 0.94, W, (bottom - 102) / 0.59), r = sheet * 0.68
    return {
      unit, dot: Math.min(W * 0.125, H * 0.062), map: above(distance(H, unit), 57, { ox: 0.02, oy: lift(0.84, unit) }), tall: 3.6,
      near: { x: W * 0.5, y: Math.max(H * 0.6, top + near), r: near }, far: { x: W * 0.5, y: Math.max(H * 0.57, top + far), r: far }, full: { x: W * 0.5, y: H * 0.6, r: over },
      end: { x: W * 0.5, y: bottom - r, r }, sheet: { x: W * 0.5, y: bottom - 30 - sheet * 0.295, width: sheet }, rim: 6,
    }
  }
  const unit = W * 0.041, room = formTop - 84 - 30, r = Math.min(W * 0.43, room / 2), end = { x: W * 0.5, y: 84 + room / 2, r }
  return {
    unit, dot: H * 0.065, map: above(distance(H, unit), 57, { ox: 0.02, oy: lift(0.79, unit) }), tall: 2.8,
    near: { x: W * 0.56, y: H * 0.6, r: W * 0.33 }, far: { x: W * 0.53, y: H * 0.555, r: W * 0.42 }, full: { x: W * 0.5, y: H * 0.6, r: over },
    end, sheet: { x: end.x, y: end.y, width: r * 1.95 }, rim: 8,
  }
}

/** 句點圈住整張地圖時的鏡頭 */
export function mapShot({ sheet }: Framing, { width, height }: Screen): Shot {
  return above(distance(height, sheet.width / 22), 70, { ox: sheet.x / width - 0.5, oy: 0.5 - sheet.y / height + (sheet.width * 0.023) / height })
}
