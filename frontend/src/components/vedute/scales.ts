export type StageNumber = 1 | 2 | 3

export function stageForRound(round: number): StageNumber {
  if (round === Number.POSITIVE_INFINITY) return 3
  if (!Number.isFinite(round) || round <= 5) return 1
  if (round <= 12) return 2
  return 3
}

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
