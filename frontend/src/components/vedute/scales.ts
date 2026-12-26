export function stackBarProportions(values: readonly number[]): number[] {
  const safe = values.map((v) => (Number.isFinite(v) && v > 0 ? v : 0))
  const total = safe.reduce((sum, v) => sum + v, 0)
  if (total <= 0) return safe.map(() => 0)
  return safe.map((v) => (v / total) * 100)
}

export function ratioPercent(part: number, total: number): number {
  if (!Number.isFinite(part) || !Number.isFinite(total) || total <= 0 || part <= 0) return 0
  if (part >= total) return 100
  return (part / total) * 100
}

const ROMAN_PAIRS: ReadonlyArray<readonly [number, string]> = [
  [1000, 'M'],
  [900, 'CM'],
  [500, 'D'],
  [400, 'CD'],
  [100, 'C'],
  [90, 'XC'],
  [50, 'L'],
  [40, 'XL'],
  [10, 'X'],
  [9, 'IX'],
  [5, 'V'],
  [4, 'IV'],
  [1, 'I'],
]

export function toRoman(value: number): string {
  const n = Math.trunc(value)
  if (!Number.isFinite(n) || n < 1 || n > 3999) return String(value)
  let remaining = n
  let out = ''
  for (const [unit, symbol] of ROMAN_PAIRS) {
    while (remaining >= unit) {
      out += symbol
      remaining -= unit
    }
  }
  return out
}
