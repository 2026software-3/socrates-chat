import { readFileSync } from 'node:fs'
import { Box3, Vector3, type BufferGeometry, type Color, type Mesh, type Object3D, type ShaderMaterial } from 'three'
import { createCompanion, type Companion } from './model'
import { defaultOutfit, isPart, partIds, slots, type Slot } from './parts-index'
import { pigments, type Pigment } from './pigments'

const everyId = (slot: Slot) => [...partIds[slot], null]
const meshes = (root: Object3D) => root.getObjectsByProperty('isMesh', true) as Mesh<BufferGeometry>[]
const bounds = (root: Object3D) => new Box3().setFromObject(root, true)

let companion: Companion
beforeEach(() => { companion = createCompanion({ light: new Vector3(), color: () => 'white' }) })
afterEach(() => companion.dispose())

it('starts in the robe and sandals with the other slots empty', () => {
  expect(defaultOutfit).toEqual({ clothes: 'robe_classic', shoes: 'sandals', accessory: null, hat: null })
  expect(companion.outfit).toEqual(defaultOutfit)
  expect(companion.slots.accessory.children).toHaveLength(0)
  expect(companion.slots.hat.children).toHaveLength(0)
})

it('offers the nine finished parts under stable identifiers', () => {
  expect(partIds).toEqual({
    clothes: ['robe_classic', 'robe_trim', 'top_06'],
    shoes: ['sandals', 'sneakers'],
    accessory: ['round', 'sunglasses', 'hoop'],
    hat: ['olive_wreath'],
  })
})

it('replaces one slot, releases its geometry and leaves the others alone', () => {
  const sandals = companion.slots.shoes.children[0]
  const base = companion.slots.base.children[0]
  let released = 0
  const robe = meshes(companion.slots.clothes)
  for (const { geometry } of robe) geometry.addEventListener('dispose', () => { released++ })

  companion.equip('clothes', 'top_06')

  expect(released).toBe(robe.length)
  expect(companion.slots.shoes.children[0]).toBe(sandals)
  expect(companion.slots.base.children[0]).toBe(base)
  expect(companion.outfit).toEqual({ ...defaultOutfit, clothes: 'top_06' })
})

it('wears one accessory at a time', () => {
  companion.equip('accessory', 'round')
  companion.equip('accessory', 'hoop')
  expect(companion.slots.accessory.children.map((part) => part.name)).toEqual(['hoop'])
})

it('rejects unknown parts and parts of another slot without changing the outfit', () => {
  expect(() => companion.equip('hat', 'hoop')).toThrow(RangeError)
  expect(() => companion.equip('clothes', 'toString')).toThrow(RangeError)
  expect(isPart('hat', 'olive_wreath')).toBe(true)
  expect(isPart('hat', 'hoop')).toBe(false)
  expect(companion.outfit).toEqual(defaultOutfit)
})

it('covers the body when clothes are empty and stands barefoot when shoes are empty', () => {
  companion.equip('clothes', null)
  companion.equip('shoes', null)
  const shirt = bounds(companion.slots.clothes)
  // A long shirt hangs below the knee, unlike an undergarment.
  expect(shirt.min.y).toBeLessThan(0.8)
  expect(bounds(companion.slots.shoes).min.y).toBeCloseTo(0.2, 2)
})

it('keeps every clothes and shoes pair grounded and clear of each other', () => {
  for (const clothes of everyId('clothes')) {
    companion.equip('clothes', clothes)
    for (const shoes of everyId('shoes')) {
      companion.equip('shoes', shoes)
      const feet = bounds(companion.slots.shoes)
      expect(feet.min.y).toBeCloseTo(0.2, 2)
      if (clothes !== 'top_06') expect(bounds(companion.slots.clothes).min.y).toBeGreaterThan(feet.max.y)
    }
  }
})

it.each(slots.flatMap((slot) => everyId(slot).map((id) => [slot, id] as const)))('builds complete geometry for %s %s', (slot, id) => {
  companion.equip(slot, id)
  for (const { geometry } of meshes(companion.slots[slot])) {
    for (const name of ['position', 'normal', 'uv']) {
      const { array } = geometry.getAttribute(name)
      expect(array.length).toBeGreaterThan(0)
      expect(array.every(Number.isFinite)).toBe(true)
    }
  }
})

it('paints only with colours declared in tokens.css', () => {
  const tokens = readFileSync(new URL('../../../styles/tokens.css', import.meta.url), 'utf8')
  const names = Object.values<Pigment>(pigments).flatMap(({ wash, hem }) => (hem ? [wash, hem] : [wash]))
  for (const name of names) expect(tokens).toMatch(new RegExp(`--${name}: #[0-9A-F]{6};`))
})

it('draws the hem of each robe in the colour token of its pigment', () => {
  const values: Record<string, string> = { 'color-aerugo': '#ff0000', 'color-ochra-graphic': '#0000ff' }
  const painted = createCompanion({ light: new Vector3(), color: (token) => values[token] ?? 'white' })
  const hem = (pigment: string) => {
    const cloth = painted.slots.clothes.getObjectByName(pigment) as Mesh<BufferGeometry, ShaderMaterial>
    return (cloth.material.uniforms.hem?.value as Color | undefined)?.getHexString('srgb-linear')
  }
  expect(hem('linenSageHem')).toBe('ff0000')
  painted.equip('clothes', 'robe_trim')
  expect(hem('linenGoldHem')).toBe('0000ff')
  painted.dispose()
})

it('stays within the drawing budget in the heaviest outfit', () => {
  const heaviest = slots.map((slot) => everyId(slot).map((id) => {
    companion.equip(slot, id)
    return size(companion.slots[slot])
  }).reduce((a, b) => (b.triangles > a.triangles ? b : a)))
  const total = [size(companion.slots.base), ...heaviest]
  // The spike used 189 meshes and 252,560 triangles without a hat.
  expect(total.reduce((sum, part) => sum + part.meshes, 0)).toBeLessThanOrEqual(45)
  expect(total.reduce((sum, part) => sum + part.triangles, 0)).toBeLessThanOrEqual(100_000)
})

function size(root: Object3D) {
  const all = meshes(root)
  return {
    meshes: all.length,
    triangles: all.reduce((sum, { geometry }) => sum + (geometry.index ?? geometry.getAttribute('position')).count / 3, 0),
  }
}
