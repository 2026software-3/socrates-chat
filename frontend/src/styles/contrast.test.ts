import { readFileSync } from 'node:fs'
import path from 'node:path'
import { contrastRatio } from './contrast'

// DESIGN.md Colors 的前景／背景組合：文字 ≥ 4.5:1（WCAG 1.4.3），元件邊界與圖形 ≥ 3:1（WCAG 1.4.11）。
const tokens = readFileSync(path.resolve(import.meta.dirname, './tokens.css'), 'utf8')

function token(name: string) {
  const value = new RegExp(`--color-${name}\\s*:\\s*([^;]+);`).exec(tokens)?.[1]?.trim()
  if (!value) throw new Error(`tokens.css 沒有 --color-${name}`)
  return value
}

const ratio = (fg: string, bg: string) => contrastRatio(token(fg), token(bg))

describe('contrastRatio', () => {
  it('黑對白是 21:1、同色是 1:1', () => {
    expect(contrastRatio('#000000', '#FFFFFF')).toBeCloseTo(21, 5)
    expect(contrastRatio('#fff', '#ffffff')).toBeCloseTo(1, 5)
  })

  it('前景與背景對調結果相同', () => {
    expect(contrastRatio('#1F1A16', '#E8E1CF')).toBeCloseTo(contrastRatio('#E8E1CF', '#1F1A16'), 10)
  })

  it('不是 #hex 時直接報錯，不默默算錯', () => {
    expect(() => contrastRatio('rgb(31 26 22 / 0.28)', '#ffffff')).toThrow(/#hex/)
  })
})

type Pair = [string, string, number?]

const TEXT: Pair[] = [
  ['ink', 'paper', 13.2],
  ['ink', 'paper-deep'],
  ['ink', 'surface'],
  ['ink-soft', 'paper', 7.7],
  ['ink-soft', 'paper-deep'],
  ['ink-soft', 'surface'],
  ['placeholder', 'paper', 5.0],
  ['placeholder', 'surface'],
  ['error', 'paper', 7.1],
  ['error', 'surface'],
  ['chalk', 'paper'],
  ['chalk', 'surface'],
  ['chalk-deep', 'paper', 6.17],
  ['chalk-deep', 'paper-deep', 5.45],
  ['aerugo', 'paper', 5.1],
  ['aerugo', 'surface', 6.7],
  ['aerugo', 'paper-deep', 4.5],
  ['aerugo', 'aerugo-wash'],
  ['ochra', 'paper', 5.2],
  ['ochra', 'surface', 6.8],
  ['ochra', 'paper-deep', 4.6],
  ['ochra', 'ochra-wash'],
  ['caeruleum', 'paper', 5.9],
  ['caeruleum', 'surface', 7.7],
  ['caeruleum', 'paper-deep', 5.2],
  ['caeruleum', 'caeruleum-wash'],
  ['ink', 'chalk-wash'],
  ['paper', 'ink'],
  ['paper', 'chalk'],
  ['paper', 'chalk-deep'],
  ['paper', 'ochra'],
]

const BOUNDARY: Pair[] = [
  ['ink', 'paper'],
  ['ink', 'paper-deep'],
  ['ink', 'surface'],
  ['ink-soft', 'paper'],
  ['ink-soft', 'surface'],
  ['chalk', 'paper'],
  ['chalk', 'paper-deep'],
  ['chalk', 'surface'],
  ['ochra-graphic', 'surface'],
  ['ochra-graphic-deep', 'surface'],
  ['ochra-graphic-deep', 'paper'],
  ['ochra-graphic-deep', 'paper-deep'],
  ['ochra-graphic-deep', 'ochra-wash'],
]

describe('Vedute token 對比', () => {
  it.each(TEXT)('文字 %s 在 %s 上 ≥ 4.5:1', (fg, bg, documented) => {
    const actual = ratio(fg, bg)
    expect(actual).toBeGreaterThanOrEqual(4.5)
    if (documented !== undefined) expect(actual).toBeCloseTo(documented, 1)
  })

  it.each(BOUNDARY)('邊界 %s 在 %s 上 ≥ 3:1', (fg, bg) => {
    expect(ratio(fg, bg)).toBeGreaterThanOrEqual(3)
  })

  it.each([
    ['chalk', 'paper-deep'],
    ['placeholder', 'paper-deep'],
  ])('已知不足：%s 在 %s 上仍低於 4.5:1（不能當文字用）', (fg, bg) => {
    expect(ratio(fg, bg)).toBeLessThan(4.5)
  })
})
