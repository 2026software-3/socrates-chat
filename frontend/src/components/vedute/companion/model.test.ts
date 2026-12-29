import { readFileSync } from 'node:fs'
import { Box3, Raycaster, Vector3, type BufferGeometry, type Color, type Mesh, type Object3D, type ShaderMaterial } from 'three'
import { createCompanion, type Companion } from './model'
import { defaultOutfit, isPart, partIds, slots, type Slot } from './parts-index'
import { pigments, type Pigment } from './pigments'

/** Shoes with shafts that reach under a hem and swallow trouser legs. */
const tallShoes: (string | null)[] = ['boots', 'santa_boots']
/** Clothes that end in trouser legs instead of a hem. */
const trousers: (string | null)[] = ['top_06', 'painter_smock', 'doctor_coat', 'santa_suit']
const everyId = (slot: Slot) => [...partIds[slot], null]
const meshes = (root: Object3D) => root.getObjectsByProperty('isMesh', true) as Mesh<BufferGeometry>[]
const bounds = (root: Object3D) => new Box3().setFromObject(root, true)

/** Lowest and highest point in each of 16 directions around the head. A triangle counts in every direction it reaches. */
function around(root: Object3D) {
  const directions = Array.from({ length: 16 }, () => ({ min: Infinity, max: -Infinity }))
  root.updateWorldMatrix(true, true)
  for (const { geometry, matrixWorld } of meshes(root)) {
    const vertices = geometry.getAttribute('position')
    const corners = geometry.index?.array ?? Array.from({ length: vertices.count }, (_, i) => i)
    for (let i = 0; i < corners.length; i += 3) {
      const triangle = [0, 1, 2].map((k) => new Vector3().fromBufferAttribute(vertices, corners[i + k]!).applyMatrix4(matrixWorld))
      const heights = triangle.map(({ y }) => y)
      for (const { x, z } of triangle) {
        const direction = directions[Math.floor((Math.atan2(x, z) / (2 * Math.PI) + 1) * 16) % 16]!
        direction.min = Math.min(direction.min, ...heights)
        direction.max = Math.max(direction.max, ...heights)
      }
    }
  }
  return directions
}

let companion: Companion
beforeEach(() => { companion = createCompanion({ light: new Vector3(), color: () => 'white' }) })
afterEach(() => companion.dispose())

it('starts in the robe and sandals with the other slots empty', () => {
  expect(defaultOutfit).toEqual({ clothes: 'robe_classic', shoes: 'sandals', accessory: null, hat: null })
  expect(companion.outfit).toEqual(defaultOutfit)
  expect(companion.slots.accessory.children).toHaveLength(0)
  expect(companion.slots.hat.children).toHaveLength(0)
})

it('offers every part under a stable identifier', () => {
  expect(partIds).toEqual({
    clothes: ['robe_classic', 'robe_trim', 'top_06', 'lunar_gown', 'painter_smock', 'doctor_coat', 'santa_suit'],
    shoes: ['sandals', 'sneakers', 'boots', 'embroidered_shoes', 'doctor_shoes', 'santa_boots'],
    accessory: ['round', 'sunglasses', 'hoop', 'ear_brush', 'face_mask'],
    hat: ['olive_wreath', 'mortarboard', 'straw_hat', 'fortune_hat', 'beret', 'santa_hat'],
  })
})

it.each(slots.flatMap((slot) => [...partIds[slot]]))('has a 512×512 transparent thumbnail for %s', (id) => {
  const file = readFileSync(new URL(`../../../assets/companion-parts/${id}.webp`, import.meta.url))
  // An extended WebP header: the alpha flag, then the canvas size minus one.
  expect(file.toString('latin1', 8, 16)).toBe('WEBPVP8X')
  expect(file[20]! & 0x10).toBe(0x10)
  expect([file.readUIntLE(24, 3) + 1, file.readUIntLE(27, 3) + 1]).toEqual([512, 512])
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
  companion.equip('accessory', 'round')
  for (const id of ['ear_brush', 'face_mask']) {
    companion.equip('accessory', id)
    expect(companion.slots.accessory.children.map((part) => part.name)).toEqual([id])
  }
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
      // Boots reach under the hem; the next test keeps their shafts inside the cloth.
      if (!trousers.includes(clothes) && !tallShoes.includes(shoes)) expect(bounds(companion.slots.clothes).min.y).toBeGreaterThan(feet.max.y)
    }
  }
})

it.each(tallShoes)('hides the shafts of %s inside long clothes and tucks trousers into them', (shoes) => {
  companion.equip('shoes', shoes)
  const intersects = (slot: Slot, y: number) => reach(companion.slots[slot], y)
  for (const clothes of ['robe_classic', 'robe_trim', 'lunar_gown', null]) {
    companion.equip('clothes', clothes)
    const hem = bounds(companion.slots.clothes).min.y
    const top = bounds(companion.slots.shoes).max.y
    expect(top).toBeGreaterThan(hem)
    for (let y = hem + 0.08; y < top; y += 0.04) expect(intersects('shoes', y)).toBeLessThan(intersects('clothes', y))
  }
  for (const clothes of trousers) {
    companion.equip('clothes', clothes)
    const cuff = bounds(companion.slots.clothes).min.y
    const top = bounds(companion.slots.shoes).max.y
    for (let y = cuff + 0.02; y < top - 0.04; y += 0.04) expect(intersects('shoes', y)).toBeGreaterThan(intersects('clothes', y))
  }
})

it('hangs the doctor coat over the trousers and above the boot shafts', () => {
  companion.equip('shoes', 'boots')
  companion.equip('clothes', 'doctor_coat')
  const coat = companion.slots.clothes.getObjectByName('shirt')!
  const legs = companion.slots.clothes.getObjectByName('navy')!
  const hem = bounds(coat).min.y
  expect(hem).toBeGreaterThan(bounds(companion.slots.shoes).max.y)
  expect(hem).toBeLessThan(1.1)
  expect(reach(coat, hem + 0.04)).toBeGreaterThan(reach(legs, hem + 0.04))
})

it('covers the nose, the mouth and the moustache with the face mask and leaves the eyes and beard out', () => {
  companion.equip('accessory', 'face_mask')
  const { base, accessory } = companion.slots
  companion.root.rotation.y = 0
  companion.root.updateMatrixWorld(true)
  /** The first surface seen from the front at a point of the head frame. */
  const front = (root: Object3D, x: number, y: number) => {
    const ray = new Raycaster(accessory.localToWorld(new Vector3(x, y, 3)), new Vector3(0, 0, -1))
    return ray.intersectObjects(meshes(root).filter(({ name }) => name !== 'outline'))[0]?.point.z ?? -Infinity
  }
  for (let x = -0.65; x <= 0.65; x += 0.05) {
    for (let y = -0.75; y <= -0.2; y += 0.05) expect(front(accessory, x, y), `${x}, ${y}`).toBeGreaterThan(front(base, x, y))
  }
  for (let y = -0.2; y <= -0.02; y += 0.03) expect(front(accessory, 0, y)).toBeGreaterThan(front(base, 0, y))
  for (const x of [-0.35, 0, 0.35]) {
    expect(front(accessory, x, 0.05)).toBe(-Infinity)
    expect(front(accessory, x, -1.05)).toBe(-Infinity)
  }
})

it('lets the tip of the Santa hat hang to one side, clear of the hair', () => {
  companion.equip('hat', 'santa_hat')
  const { min, max } = bounds(companion.slots.hat)
  expect(max.x + min.x).toBeGreaterThan(0.2)
  // The camera cuts the picture off above this height.
  expect(max.y).toBeLessThan(5.25)
})

it('keeps every hat above the glasses, the brush behind the ear and the face mask', () => {
  const worn = (slot: Slot, id: string) => {
    companion.equip(slot, id)
    return around(companion.slots[slot])
  }
  const hats = partIds.hat.map((id) => [id, worn('hat', id)] as const)
  for (const accessory of ['round', 'sunglasses', 'ear_brush', 'face_mask']) {
    worn('accessory', accessory).forEach(({ max }, direction) => {
      // A hat may hang lower where nothing is worn, such as the tip of the Santa hat.
      for (const [id, hat] of hats) expect(hat[direction]!.min, `${id} over ${accessory}`).toBeGreaterThan(max)
    })
  }
})

it('keeps the wings of the fortune hat within the width of the plinth', () => {
  companion.equip('hat', 'fortune_hat')
  const { min, max } = bounds(companion.slots.hat)
  // The plinth, 1.76 in radius, always fits the picture.
  expect(Math.max(-min.x, max.x)).toBeLessThan(1.76)
})

it('tips the board of the graduation cap up over the face', () => {
  companion.equip('hat', 'mortarboard')
  const { geometry } = companion.slots.hat.getObjectByName('navy') as Mesh<BufferGeometry>
  const { array } = geometry.getAttribute('position')
  const corners = Array.from({ length: array.length / 3 }, (_, i) => new Vector3().fromArray(array, i * 3)).sort((a, b) => a.z - b.z)
  expect(corners.at(-1)!.y).toBeGreaterThan(corners[0]!.y)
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
  painted.equip('clothes', 'lunar_gown')
  expect(hem('cinnabarHem')).toBe('0000ff')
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

/** How far a part extends sideways at one height, measured on the edges that cross it. */
function reach(root: Object3D, y: number) {
  root.updateWorldMatrix(true, true)
  let widest = 0
  for (const node of meshes(root)) {
    if (node.name === 'outline') continue
    const positions = node.geometry.getAttribute('position')
    const index = node.geometry.index!
    const corner = (i: number) => node.localToWorld(new Vector3().fromBufferAttribute(positions, index.getX(i)))
    for (let i = 0; i < index.count; i += 3) {
      const triangle = [corner(i), corner(i + 1), corner(i + 2)]
      triangle.forEach((a, k) => {
        const b = triangle[(k + 1) % 3]!
        if ((a.y - y) * (b.y - y) < 0) widest = Math.max(widest, Math.abs(a.lerp(b, (y - a.y) / (b.y - a.y)).x))
      })
    }
  }
  return widest
}

function size(root: Object3D) {
  const all = meshes(root)
  return {
    meshes: all.length,
    triangles: all.reduce((sum, { geometry }) => sum + (geometry.index ?? geometry.getAttribute('position')).count / 3, 0),
  }
}
