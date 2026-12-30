/** 對話頁定位到某一回合的網址片段。只放回合，不放原句或摘要。 */
export const roundHash = (round: number) => `#round-${round}`

/** 網址片段指的回合；不是回合時是 null。 */
export function roundFromHash(hash: string): number | null {
  const found = /^#round-([1-9]\d*)$/.exec(hash)
  return found ? Number(found[1]) : null
}
