import {
  BoxGeometry, BufferAttribute, BufferGeometry, CylinderGeometry, Euler, ExtrudeGeometry, LatheGeometry, Matrix4, Path, Shape, SphereGeometry, Vector2,
} from 'three'
import { mergeGeometries } from 'three/addons/utils/BufferGeometryUtils.js'
import { worldX, worldZ } from './plan'

/** 材質編號：著色器（shaders.ts）依它決定怎麼刻 */
export const material = { marble: 0, ashlar: 1, roof: 3, dark: 4, ground: 6, column: 7, figure: 8, city: 9 } as const
type Material = (typeof material)[keyof typeof material]
type Turn = { shade?: number; rx?: number; ry?: number; rz?: number }

export function merge(geometries: BufferGeometry[]) {
  const merged = mergeGeometries(geometries)
  if (!merged) throw new Error('Geometries cannot be merged')
  return merged
}

/** 每個頂點記下材質、明暗、屬於哪一棟、繞柱子的角度 */
export function tag(geometry: BufferGeometry, kind: Material, shade: number, id: number, angles?: ArrayLike<number>) {
  const { count } = geometry.getAttribute('position')
  const meta = new Float32Array(count * 4)
  for (let i = 0; i < count; i++) meta.set([kind, shade, id, angles?.[i] ?? 0], i * 4)
  return geometry.setAttribute('meta', new BufferAttribute(meta, 4))
}

/** 一棟建築：在本地座標堆積木（正面朝 +z），done() 合併後放到平面圖的位置 */
export class Building {
  private readonly pieces: BufferGeometry[] = []
  private readonly id: number
  private readonly placement: Matrix4

  constructor(id: number, planX: number, planY: number, turn = 0) {
    this.id = id
    this.placement = new Matrix4().makeRotationY(turn).setPosition(worldX(planX), 0, worldZ(planY))
  }

  add(shape: BufferGeometry, kind: Material, x = 0, y = 0, z = 0, { shade = 1, rx = 0, ry = 0, rz = 0 }: Turn = {}) {
    const flat = shape.index ? shape.toNonIndexed() : shape
    const piece = new BufferGeometry()
    piece.setAttribute('position', flat.getAttribute('position').clone())
    piece.setAttribute('normal', flat.getAttribute('normal').clone())
    tag(piece, kind, shade, this.id, flat.hasAttribute('angle') ? flat.getAttribute('angle').array : undefined)
    this.pieces.push(piece.applyMatrix4(new Matrix4().makeRotationFromEuler(new Euler(rx, ry, rz)).setPosition(x, y, z)))
    return this
  }

  /** y 是底面的高度 */
  box(width: number, height: number, depth: number, kind: Material, x: number, y: number, z: number, turn?: Turn) {
    return this.add(new BoxGeometry(width, height, depth), kind, x, y + height / 2, z, turn)
  }

  done() {
    return merge(this.pieces).applyMatrix4(this.placement)
  }
}

/** 旋轉體，profile 是 [半徑, 高度]；角度留給柱子刻凹槽 */
export function lathe(profile: [number, number][], segments: number) {
  const geometry = new LatheGeometry(profile.map(([radius, height]) => new Vector2(radius, height)), segments)
  const uv = geometry.getAttribute('uv')
  geometry.setAttribute('angle', new BufferAttribute(Float32Array.from({ length: uv.count }, (_, i) => uv.getX(i)), 1))
  return geometry.toNonIndexed()
}

export function triangle(width: number, height: number) {
  const shape = new Shape()
  shape.moveTo(-width / 2, 0)
  shape.lineTo(width / 2, 0)
  shape.lineTo(0, height)
  shape.closePath()
  return shape
}

const extrude = (shape: Shape, depth: number) => new ExtrudeGeometry(shape, { depth, bevelEnabled: false })

/** 平均排開 count 個 */
export function row(count: number, from: number, to: number, place: (at: number, i: number) => void) {
  for (let i = 0; i < count; i++) place(count > 1 ? from + ((to - from) * i) / (count - 1) : (from + to) / 2, i)
}

export function steps(building: Building, width: number, count: number, height: number, tread: number, x: number, z: number) {
  for (let i = 0; i < count; i++) building.box(width, height * (count - i), tread, material.ashlar, x, 0, z + tread * (i + 0.5))
}

const orders = new Map<string, { shaft: BufferGeometry; capital: BufferGeometry }>()

/** 多立克柱：沒有柱礎，柱頭是一塊圓墊加方板 */
export function doric(building: Building, x: number, y: number, z: number, height: number, radius: number, segments = 16) {
  const key = [height, radius, segments].join()
  let order = orders.get(key)
  if (!order) {
    const cap = radius * 1.15
    const shaft = Array.from({ length: 7 }, (_, i): [number, number] => [radius * (1 - 0.2 * (i / 6) ** 1.5), ((height - cap) * i) / 6])
    const capital: [number, number][] = [
      [radius * 0.8, height - cap], [radius * 0.86, height - cap * 0.94], [radius * 0.82, height - cap * 0.88],
      [radius * 1.24, height - cap * 0.5], [radius * 1.28, height - cap * 0.42],
    ]
    order = { shaft: lathe(shaft, segments), capital: lathe(capital, segments) }
    orders.set(key, order)
  }
  building.add(order.shaft, material.column, x, y, z).add(order.capital, material.marble, x, y, z)
    .box(radius * 2.7, radius * 0.48, radius * 2.7, material.marble, x, y + height - radius * 0.48, z)
}

type Side = 'front' | 'back' | 'left' | 'right'
type Block = { width: number; depth: number; y: number; height: number; x?: number; z?: number }

/** 多立克檐部：素面楣樑、三槽板、挑檐。回傳頂端的高度 */
export function frieze(building: Building, { width, depth, y, height, x = 0, z = 0 }: Block, gap: number, sides: Side[] = ['front', 'back', 'left', 'right']) {
  const { marble } = material
  building.box(width, height * 0.38, depth, marble, x, y, z)
    .box(width + 0.02, height * 0.06, depth + 0.02, marble, x, y + height * 0.38, z)
    .box(width - 0.015, height * 0.36, depth - 0.015, marble, x, y + height * 0.44, z, { shade: 0.88 })
    .box(width + height * 0.5, height * 0.2, depth + height * 0.5, marble, x, y + height * 0.8, z)
  for (const side of sides) {
    const along = side === 'front' || side === 'back'
    const length = (along ? width : depth) - gap * 0.4
    const out = side === 'front' || side === 'right' ? 1 : -1
    const count = Math.max(2, Math.round(length / gap))
    for (let i = 0; i <= count; i++) {
      for (const groove of [-1, 0, 1]) {
        const at = -length / 2 + (i / count) * length + groove * gap * 0.13
        if (along) building.box(gap * 0.09, height * 0.36, 0.02, marble, x + at, y + height * 0.44, z + (out * depth) / 2)
        else building.box(0.02, height * 0.36, gap * 0.09, marble, x + (out * width) / 2, y + height * 0.44, z + at)
      }
    }
  }
  return y + height
}

const tiles = (length: number, depth: number, thickness: number) => new BoxGeometry(length, thickness, depth)

/** 山牆朝前後的瓦頂 */
export function pediment(building: Building, { width, depth, y, height, x = 0, z = 0 }: Block) {
  const frame = triangle(width, height)
  frame.holes.push(new Path([
    new Vector2(-width / 2 + height * 0.75, height * 0.14), new Vector2(0, height * 0.78), new Vector2(width / 2 - height * 0.75, height * 0.14),
  ]))
  for (const front of [depth / 2 - 0.07, -depth / 2 - 0.02]) building.add(extrude(frame, 0.09), material.marble, x, y, z + front)
  building.add(extrude(triangle(width * 0.97, height * 0.96), depth - 0.1), material.marble, x, y, z - depth / 2 + 0.02, { shade: 0.8 })
  const length = Math.hypot(width / 2, height) + 0.05, slope = Math.atan2(height, width / 2)
  for (const side of [-1, 1]) {
    building.add(tiles(length, depth + 0.12, 0.04), material.roof, x + (side * width) / 4, y + height / 2 + 0.03, z, { rz: -side * slope })
  }
}

/** 屋脊沿長邊的瓦頂 */
export function ridge(building: Building, { width, depth, y, height, x = 0, z = 0 }: Block) {
  building.add(extrude(triangle(depth, height), width), material.marble, x - width / 2, y, z, { ry: Math.PI / 2, shade: 0.84 })
  const length = Math.hypot(depth / 2, height) + 0.05, slope = Math.atan2(height, depth / 2)
  for (const side of [-1, 1]) {
    building.add(tiles(width + 0.1, length, 0.04), material.roof, x, y + height / 2 + 0.03, z + (side * depth) / 4, { rx: side * slope })
  }
}

/** 披袍的人：只求剪影 */
export function statue(building: Building, x: number, y: number, z: number, height: number, turn = 0) {
  const { figure } = material
  const body = lathe(([[0.125, 0], [0.13, 0.08], [0.115, 0.4], [0.13, 0.6], [0.15, 0.76], [0.12, 0.82], [0.04, 0.85], [0.04, 0.88]] as const)
    .map(([radius, up]): [number, number] => [radius * height, up * height]), 12).scale(1, 1, 0.66)
  const head = new SphereGeometry(0.062 * height, 10, 8).scale(0.9, 1.15, 1)
  building.add(body, figure, x, y, z, { ry: turn, shade: 0.86 }).add(head, figure, x, y + 0.935 * height, z, { shade: 0.9 })
  // 搭在臂上的袍褶
  const cos = Math.cos(turn), sin = Math.sin(turn)
  const at = (a: number, b: number) => [x + (a * cos + b * sin) * height, z + (-a * sin + b * cos) * height] as const
  const [ax, az] = at(-0.12, 0.07), [bx, bz] = at(0.02, 0.09)
  building.add(new CylinderGeometry(0.035 * height, 0.05 * height, 0.5 * height, 7), figure, ax, y + 0.44 * height, az, { ry: turn, shade: 0.7 })
    .add(new CylinderGeometry(0.028 * height, 0.034 * height, 0.32 * height, 7), figure, bx, y + 0.63 * height, bz, { ry: turn, rz: 1, shade: 0.8 })
}
