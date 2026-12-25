/**
 * 雅典阿哥拉的平面圖：220 × 150，北在上，一格約一公尺，尺寸和內頁側欄的平面圖相同。
 * 位置依西元前五世紀末的阿哥拉示意，不是考古復原。
 */
export const places = ['south', 'tholos', 'zeus', 'heroes', 'hephaistos', 'metroon', 'basileios'] as const
export type Place = (typeof places)[number]
export type Point = readonly [x: number, y: number]

/** 品牌的希臘文副標：蘇格拉底的談話 */
export const SCHOOL = 'ΣΩΚΡΑΤΟΥΣ ΔΙΑΤΡΙΒΗ'

export const PLAN = { width: 220, height: 150 }

/** pin：建築的中心；la：希臘文地名。內頁的平面圖與銘文也用這份 */
export const sites: Record<Place, { pin: Point; la: string }> = {
  south: { pin: [118, 132], la: 'ΝΟΤΙΑ ΣΤΟΑ' },
  tholos: { pin: [58, 111], la: 'ΘΟΛΟΣ' },
  zeus: { pin: [61, 49], la: 'ΣΤΟΑ ΤΟΥ ΔΙΟΣ' },
  heroes: { pin: [84, 107], la: 'ΕΠΩΝΥΜΟΙ' },
  hephaistos: { pin: [25, 60], la: 'ΗΦΑΙΣΤΕΙΟΝ' },
  metroon: { pin: [58, 86], la: 'ΜΗΤΡΩΟΝ' },
  basileios: { pin: [65.5, 15], la: 'ΣΤΟΑ ΒΑΣΙΛΕΙΟΣ' },
}

/** 平面圖座標 → 世界座標（一單位是平面圖的 10 格，y 朝上） */
export const worldX = (x: number) => (x - PLAN.width / 2) / 10
export const worldZ = (y: number) => (y - PLAN.height / 2) / 10

/** 他走的路：從泛雅典娜大道進來 → 宙斯柱廊 → 檔案館 → 往北到王者柱廊 */
export const road: readonly Point[] = [
  [178, 109], [164, 94], [150, 79], [137, 67.5], [122, 61], [104, 59], [92, 57.5], [85, 58.5],
  [82.5, 66], [83, 76], [85.5, 85], [92.5, 80], [95, 66], [92, 48], [86, 32], [80, 19],
]

/** 泛雅典娜大道從 avenue[0] 斜穿到 avenue[1] */
export const avenue: readonly [Point, Point] = [[106, 34], [190, 122]]

// 淡色的部分：街區、彩繪柱廊、十二神祭壇
export const BLOCKS = [
  'M0 0h50v7H26v14H0z', 'M106 2.5h36v9h-36z', 'M152 0h68v8h-68z', 'M212 40h8v78h-8z',
  'M94 27h9v9h-9z', 'M0 96h32v28H0z', 'M60 144h120v6H60z',
]
export const AVENUE = 'M84 0 C 96 20, 112 40, 150 78 S 186 118, 202 138'
export const HILL = [
  'M25 41C39 41 47 50 47 60S39 80 25 80S3 71 3 60S11 41 25 41z',
  'M25 45C36 45 43.5 52 43.5 60S36 76 25 76S6.5 69 6.5 60S14 45 25 45z',
]
export const LABELS = [
  { text: 'ΑΓΟΡΑ', x: 97, y: 112, size: 8, gap: 2, turn: 0 },
  { text: 'ΔΡΟΜΟΣ', x: 165, y: 82, size: 6, gap: 1.4, turn: 47 },
]

/** 畫成 3D 地面的貼圖：黑底，越白墨越重。建築由 3D 模型壓平而成，這裡不畫。 */
export function drawPlan(context: CanvasRenderingContext2D, scale: number, font: string) {
  const { width, height } = PLAN
  context.save()
  context.scale(scale, scale)
  context.fillStyle = 'black'
  context.fillRect(0, 0, width, height)
  context.fillStyle = context.strokeStyle = 'white'
  context.lineJoin = 'round'
  for (const block of BLOCKS.map((d) => new Path2D(d))) {
    context.save()
    context.globalAlpha = 0.1
    context.fill(block)
    context.restore()
    context.save()
    context.clip(block)
    context.lineWidth = 0.16
    context.beginPath()
    for (let x = -160; x < 380; x += 1.5) {
      context.moveTo(x, 0)
      context.lineTo(x + height, height)
    }
    context.stroke()
    context.restore()
    context.lineWidth = 0.35
    context.stroke(block)
  }
  context.globalAlpha = 0.87
  context.lineWidth = 0.3
  for (const d of HILL) context.stroke(new Path2D(d))
  context.lineWidth = 0.6
  context.setLineDash([2.5, 2])
  context.stroke(new Path2D(AVENUE))
  for (const { text, x, y, size, gap, turn } of LABELS) {
    context.save()
    context.translate(x, y)
    context.rotate((turn * Math.PI) / 180)
    context.font = `${size}px ${font}`
    context.letterSpacing = `${gap}px`
    context.fillText(text, 0, 0)
    context.restore()
  }
  context.restore()
}
