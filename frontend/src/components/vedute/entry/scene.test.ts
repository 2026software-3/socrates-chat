import type { BufferGeometry } from 'three'
import { buildAgora, building } from './agora'
import { places, road, sites } from './plan'
import { modeOf } from './layout'
import { rail } from './camera'
import { framing } from './framing'

const triangles = (geometry: BufferGeometry) => geometry.getAttribute('position').count / 3

describe('the Agora model', () => {
  const parts = buildAgora()

  it('stands every place where the map draws it', () => {
    for (const place of places) {
      const geometry = parts[place]
      geometry.computeBoundingBox()
      const { min, max } = geometry.boundingBox!
      const [x, z] = sites[place].pin.map((value, axis) => (value - (axis ? 75 : 110)) / 10) as [number, number]
      expect((min.x + max.x) / 2, `${place} x`).toBeCloseTo(x, 0)
      expect((min.z + max.z) / 2, `${place} z`).toBeCloseTo(z, 0)
      expect(max.y, `${place} height`).toBeGreaterThan(0.8)
    }
  })

  it('tags every vertex with its building, so the pointer can raise one at a time', () => {
    for (const [name, id] of Object.entries(building)) {
      const meta = parts[name as keyof typeof building].getAttribute('meta')
      expect(meta.getZ(0), name).toBe(id)
      expect(meta.getZ(meta.count - 1), name).toBe(id)
    }
  })

  it('stays light enough for a phone', () => {
    expect(Object.values(parts).reduce((sum, part) => sum + triangles(part), 0)).toBeLessThan(200_000)
  })
})

it('keeps his road outside every building', () => {
  const parts = buildAgora()
  for (const place of places) {
    parts[place].computeBoundingBox()
    const { min, max } = parts[place].boundingBox!
    for (const [px, py] of road) {
      const x = (px - 110) / 10, z = (py - 75) / 10
      expect(x > min.x && x < max.x && z > min.z && z < max.z, `${place} at ${px},${py}`).toBe(false)
    }
  }
})

it.each([
  [1440, 900, 'desk'], [1180, 820, 'desk'], [1040, 760, 'desk'],
  [820, 1180, 'tab'], [768, 1024, 'tab'],
  [393, 852, 'phone'], [375, 667, 'phone'], [620, 900, 'phone'],
  [844, 390, 'low'], [667, 375, 'low'],
])('lays out %i × %i as %s', (width, height, mode) => {
  expect(modeOf(width, height)).toBe(mode)
})

it.each([
  ['Galaxy S23', 360, 725, 669], ['Galaxy Tab S9', 800, 1186, 1106], ['Galaxy Tab S9 landscape', 1280, 706, 626],
  ['small phone', 320, 640, 560], ['iPhone landscape', 844, 390, 340], ['desktop', 1440, 900, 900],
])('keeps the lowest building in view while the address bar is showing: %s', (_name, width, height, visible) => {
  const { south } = buildAgora()
  south.computeBoundingBox()
  const z = south.boundingBox!.max.z
  const { map, unit } = framing({ width, height, visible, mode: modeOf(width, visible), formTop: visible / 2 })
  // 地面上離鏡頭中心 z 的一點，落在畫面上多高
  const distance = Math.hypot(map.py, map.pz - map.tz), sin = map.py / distance, cos = (map.pz - map.tz) / distance
  const bottom = height * (0.5 - map.oy) + (unit * z * sin * distance) / (distance - z * cos)
  expect(bottom).toBeLessThan(visible - 12)
  expect(bottom).toBeGreaterThan(visible * 0.85)
})

it('moves the camera through every stop without overshooting', () => {
  const { at, paths, vars } = rail([[0, { x: 0 }], [4, { x: 2 }], [6, { x: 2 }], [10, { x: 5 }]])
  const x = paths.x!
  expect(at).toBe(0)
  expect(vars.duration).toBe(10)
  expect(x[0]).toBe(0)
  expect(x.at(-1)).toBeCloseTo(5)
  expect(x[Math.round((x.length - 1) * 0.4)]).toBeCloseTo(2)
  expect(x.every((value, i) => i === 0 || value >= x[i - 1]! - 1e-9)).toBe(true)
})
