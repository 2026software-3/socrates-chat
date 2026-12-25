/** 鏡頭：p 站的位置、t 看的位置；ox、oy 把主體往右、往上移多少（畫面比例） */
export type Shot = {
  px: number; py: number; pz: number
  tx: number; ty: number; tz: number
  fov: number; ox: number; oy: number
}
export type Stand = { p: readonly [number, number, number]; t: readonly [number, number, number]; fov: number }

const RAD = Math.PI / 180

export const stand = ({ p, t, fov }: Stand, ox = 0, oy = 0): Shot => ({
  px: p[0], py: p[1], pz: p[2], tx: t[0], ty: t[1], tz: t[2], fov, ox, oy,
})

/** 從空中往下看：distance 多遠、pitch 俯角、yaw 轉多少 */
export function above(distance: number, pitch: number, { ox = 0, oy = 0, yaw = 0, tx = 0, tz = 0 } = {}): Shot {
  const across = distance * Math.cos(pitch * RAD)
  return {
    px: tx + across * Math.sin(yaw * RAD), py: distance * Math.sin(pitch * RAD), pz: tz + across * Math.cos(yaw * RAD),
    tx, ty: 0, tz, fov: 30, ox, oy,
  }
}

/** 三個鏡位都從東邊往西看，和建築的正面相對。narrow 是直放手機。 */
export const stops = (narrow: boolean) => ({
  near: { p: [3, 1.55, 0.7], t: [-4.4, 1.35, -2.2], fov: narrow ? 56 : 42 },
  zeus: { p: [1.15, 1.2, 0.15], t: [narrow ? -3.6 : -4.3, 1.12, -2.45], fov: narrow ? 62 : 47 },
  zeusClose: { p: [0.95, 1.16, 0], t: [narrow ? -3.6 : -4.3, 1.1, -2.5], fov: narrow ? 62 : 47 },
  pass: { p: [0.95, 1.12, 0.55], t: [-4.3, 1.2, -0.9], fov: narrow ? 60 : 48 },
  round: { p: [0.85, 1.1, 1], t: [-4.3, 1.3, 0.3], fov: narrow ? 62 : 52 },
  metroon: { p: [0.75, 1.1, 1.3], t: [-4.4, 1.42, 1], fov: narrow ? 64 : 54 },
  metroonClose: { p: [0.62, 1.08, 1.28], t: [-4.4, 1.46, 1], fov: narrow ? 64 : 54 },
}) satisfies Record<string, Stand>

type Key<T> = readonly [time: number, values: T]

/** 單調三次內插的切線：曲線不會衝過關鍵點 */
function tangents(times: number[], values: number[]) {
  const gap = (i: number) => times[i + 1]! - times[i]!
  const slope = (i: number) => (values[i + 1]! - values[i]!) / gap(i)
  return values.map((_, i) => {
    if (i === 0 || i === values.length - 1) return 0
    const before = slope(i - 1), after = slope(i)
    if (before * after <= 0) return 0
    const a = 2 * gap(i) + gap(i - 1), b = gap(i) + 2 * gap(i - 1)
    return (a + b) / (a / before + b / after)
  })
}

/** 平滑通過每個關鍵點，回傳 GSAP tween 的開始時間與設定 */
export function rail<T extends Record<string, number>>(keys: readonly Key<T>[]) {
  const times = keys.map(([time]) => time)
  const start = times[0]!, end = times.at(-1)!
  const samples = Math.max(8, Math.round((end - start) * 6))
  const paths: Record<string, number[]> = {}
  for (const name of Object.keys(keys[0]![1])) {
    const values = keys.map(([, key]) => key[name]!)
    const slopes = tangents(times, values)
    let i = 0
    paths[name] = Array.from({ length: samples + 1 }, (_, sample) => {
      const time = start + ((end - start) * sample) / samples
      while (i < times.length - 2 && time > times[i + 1]!) i++
      const span = times[i + 1]! - times[i]!
      const u = Math.min(1, (time - times[i]!) / span), u2 = u * u, u3 = u2 * u
      return (2 * u3 - 3 * u2 + 1) * values[i]! + (u3 - 2 * u2 + u) * span * slopes[i]!
        + (3 * u2 - 2 * u3) * values[i + 1]! + (u3 - u2) * span * slopes[i + 1]!
    })
  }
  return { at: start, paths, vars: { keyframes: { ...paths, easeEach: 'none', ease: 'none' }, duration: end - start, ease: 'none' } }
}
