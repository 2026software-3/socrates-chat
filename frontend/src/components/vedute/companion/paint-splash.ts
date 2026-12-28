import { BufferGeometry, Float32BufferAttribute, type Object3D } from 'three'
import type { PigmentName } from './pigments'
import { mesh, type Triple } from './shapes'

type Paint = Extract<PigmentName, `paint${string}`>
type Splash = {
  paint: Paint
  /** Centre and reach of the splash on the unrolled cloth. */
  x: number
  y: number
  size: number
  /** Picks the outline and the droplets; the same seed always draws the same splash. */
  seed: number
  runs?: boolean
}

function chance(seed: number) {
  const n = Math.sin(seed * 127.1) * 43758.5453
  return n - Math.floor(n)
}

/** An uneven blot with flung droplets, laid on the cloth. `onto` maps the unrolled cloth, x to the right, to the garment. */
export function paintSplash(part: Object3D, onto: (x: number, y: number) => Triple, { paint, x, y, size, seed, runs }: Splash) {
  const positions: number[] = []
  const indices: number[] = []

  // Two rings let a large blot bend with the cloth.
  function blot(centerX: number, centerY: number, points: number, radius: (angle: number, i: number) => number, rings = [1]) {
    const start = positions.length / 3
    positions.push(...onto(centerX, centerY))
    for (const share of rings) {
      for (let i = 0; i < points; i++) {
        const angle = (2 * Math.PI * i) / points
        const r = radius(angle, i) * share
        positions.push(...onto(centerX + Math.cos(angle) * r, centerY + Math.sin(angle) * r))
      }
    }
    for (let i = 0; i < points; i++) {
      const a = start + 1 + i
      const b = start + 1 + ((i + 1) % points)
      indices.push(start, a, b)
      if (rings.length > 1) indices.push(a, a + points, b + points, a, b + points, b)
    }
  }

  blot(x, y, 36, (angle, i) => {
    const spike = i % 3 ? 0 : 0.34 * chance(seed * 31 + i)
    return size * (0.62 + 0.13 * Math.sin(3 * angle + seed) + 0.12 * Math.sin(5 * angle + seed * 2.3) + spike)
  }, [0.5, 1])
  const droplets = 5 + Math.floor(chance(seed) * 3)
  for (let i = 0; i < droplets; i++) {
    const angle = chance(seed * 7 + i) * Math.PI * 2
    const distance = size * (1.05 + 0.55 * chance(seed * 13 + i))
    const r = size * (0.06 + 0.11 * chance(seed * 17 + i))
    blot(x + Math.cos(angle) * distance, y + Math.sin(angle) * distance, 8, () => r)
  }
  if (runs) {
    const half = size * 0.1
    for (const [offset, length] of [[0.15, 1.6], [-0.27, 1.2]] as const) {
      const start = positions.length / 3
      const middle = x + size * offset
      for (let i = 0; i <= 6; i++) {
        const level = y - size * (0.3 + ((length - 0.3) * i) / 6)
        positions.push(...onto(middle - half, level), ...onto(middle + half, level))
        const k = start + 2 * i
        if (i) indices.push(k - 2, k, k - 1, k - 1, k, k + 1)
      }
      blot(middle, y - size * length, 8, () => half * 1.5)
    }
  }

  const geometry = new BufferGeometry()
  geometry.setAttribute('position', new Float32BufferAttribute(positions, 3))
  geometry.setIndex(indices)
  geometry.computeVertexNormals()
  mesh(part, geometry, paint)
}
