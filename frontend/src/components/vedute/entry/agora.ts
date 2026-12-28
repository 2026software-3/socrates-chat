import { BoxGeometry, ConeGeometry, CylinderGeometry, IcosahedronGeometry, PlaneGeometry, type BufferGeometry } from 'three'
import { Building, doric, frieze, lathe, material, merge, pediment, ridge, row, statue, steps, tag } from './masonry'
import { avenue, sites, worldX, worldZ, type Place, type Point } from './plan'

/** 每一部分的編號，也是著色器裡 rise 陣列的位置 */
export const building = {
  ground: 0, metroon: 1, heroes: 2, zeus: 3, basileios: 4, south: 5, hephaistos: 6, tholos: 7, city: 8,
} as const satisfies Record<Place | 'ground' | 'city', number>
export type Part = keyof typeof building

const EAST = Math.PI / 2
const { marble, ashlar, roof, dark, ground, figure, city } = material
const site = (place: Place, turn: number) => new Building(building[place], ...sites[place].pin, turn)

/** 古典胸像放在宙斯柱廊前的方柱上 */
export const bustStand = { x: worldX(78), y: 0.98, z: worldZ(47) }

/** 大道的直線：法向量 x、z 與距離，著色器用來鋪路 */
export const avenueLine = (() => {
  const [from, to] = avenue.map(([x, y]) => [worldX(x), worldZ(y)] as const) as [Point, Point]
  const length = Math.hypot(to[0] - from[0], to[1] - from[1])
  const x = -(to[1] - from[1]) / length, z = (to[0] - from[0]) / length
  return [x, z, x * from[0] + z * from[1]] as const
})()

/** 宙斯柱廊：兩翼往前伸，中間九柱、兩翼各六柱，朝東。相傳蘇格拉底在這裡和朋友談話。 */
function zeus() {
  const p = site('zeus', EAST), floor = 0.12, h = 1.12, r = 0.052
  p.box(4.24, 0.06, 1.3, marble, 0, 0, -0.08).box(4.16, floor, 1.22, marble, 0, 0, -0.08)
  for (const s of [-1, 1]) p.box(1.06, 0.06, 1.86, marble, s * 1.59, 0, 0.2).box(0.98, floor, 1.78, marble, s * 1.59, 0, 0.2)
  p.box(4.1, h, 0.1, ashlar, 0, floor, -0.6, { shade: 0.8 })
  for (const s of [-1, 1]) p.box(0.1, h, 1.1, ashlar, s * 2, floor, -0.1).box(0.1, h, 0.42, ashlar, s * 2, floor, 0.66)
  row(9, -0.94, 0.94, (x) => doric(p, x, floor, 0.44, h, r))
  row(7, -1.65, 1.65, (x) => doric(p, x, floor, -0.1, h, r * 0.8, 12))
  for (const s of [-1, 1]) {
    row(6, s * 1.59 - 0.41, s * 1.59 + 0.41, (x) => doric(p, x, floor, 1, h, r))
    row(2, 0.63, 0.82, (z) => doric(p, s * 1.59 - s * 0.41, floor, z, h, r, 14))
  }
  p.box(4, h * 0.6, 0.012, marble, 0, floor + h * 0.25, -0.545, { shade: 1.05 }) // 牆上的畫
  const y = frieze(p, { width: 4.12, depth: 1.16, y: floor + h, height: 0.24, z: -0.08 }, 0.21)
  ridge(p, { width: 4.2, depth: 1.26, y, height: 0.34, z: -0.08 })
  for (const s of [-1, 1]) {
    frieze(p, { width: 0.96, depth: 1.6, y: floor + h, height: 0.24, x: s * 1.59, z: 0.28 }, 0.19, ['front', 'left', 'right'])
    pediment(p, { width: 1.08, depth: 1.7, y, height: 0.3, x: s * 1.59, z: 0.28 })
    statue(p, s * 1.59, y + 0.32, 1.06, 0.3)
  }
  return p.done()
}

/** 王者柱廊：小而舊，八柱夾在兩牆之間，朝東 */
function basileios() {
  const p = site('basileios', EAST), floor = 0.12, h = 0.98
  p.box(2.08, 0.06, 1.18, marble, 0, 0, 0).box(2, floor, 1.1, marble, 0, 0, 0)
  p.box(1.94, h, 0.1, ashlar, 0, floor, -0.48, { shade: 0.8 })
  for (const s of [-1, 1]) p.box(0.1, h, 1.02, ashlar, s * 0.92, floor, 0)
  row(8, -0.75, 0.75, (x) => doric(p, x, floor, 0.45, h, 0.048))
  row(4, -0.6, 0.6, (x) => doric(p, x, floor, -0.05, h, 0.04, 12))
  p.box(0.34, 0.7, 0.03, dark, 0, floor, -0.42)
  const y = frieze(p, { width: 1.96, depth: 1.04, y: floor + h, height: 0.22 }, 0.21)
  ridge(p, { width: 2.06, depth: 1.14, y, height: 0.32 })
  for (const s of [-1, 1]) statue(p, s * 0.98, y + 0.3, 0, 0.28, EAST)
  return p.done()
}

/** 檔案館：舊議事廳，後來是眾神之母的聖所和國家檔案庫。方形、四坡頂，朝東。 */
function metroon() {
  const p = site('metroon', EAST), floor = 0.18, h = 1.34
  steps(p, 2.3, 3, 0.06, 0.07, 0, 1.02)
  p.box(2.24, floor, 2.2, marble, 0, 0, 0)
  for (const s of [-1, 1]) p.box(0.14, h, 2.1, ashlar, s, floor, 0).box(0.18, h, 0.16, marble, s, floor, 0.98)
  p.box(2, h, 0.12, ashlar, 0, floor, -1).box(1.96, h, 0.1, ashlar, 0, floor, 0.5, { shade: 0.86 })
  row(5, -0.64, 0.64, (x) => doric(p, x, floor, 0.97, h, 0.066, 20))
  p.box(0.4, 1, 0.03, dark, 0, floor, 0.56).box(0.5, 0.06, 0.06, marble, 0, floor + 1, 0.57)
  for (const s of [-1, 1]) { // 門框，以及牆上的石刻文書
    p.box(0.05, 1, 0.05, marble, s * 0.225, floor, 0.57).box(0.36, 0.72, 0.02, marble, s * 0.62, floor + 0.28, 0.56)
    for (let i = 0; i < 5; i++) p.box(0.3, 0.014, 0.012, dark, s * 0.62, floor + 0.38 + i * 0.12, 0.572)
  }
  const y = frieze(p, { width: 2.16, depth: 2.16, y: floor + h, height: 0.28 }, 0.22)
  p.add(new ConeGeometry(1.66, 0.62, 4, 1).rotateY(Math.PI / 4), roof, 0, y + 0.31, 0)
  return p.done()
}

/** 圓堂：執政團吃飯、值夜的地方。沒有外圈的柱子，尖頂像一頂遮陽帽。 */
function tholos() {
  const p = site('tholos', EAST)
  p.add(lathe([[1, 0], [1, 0.07], [0.95, 0.07], [0.95, 0.12], [0, 0.12]], 44), marble)
    .add(lathe([[0.88, 0.12], [0.88, 1.2]], 44), ashlar)
    .add(lathe([[0.88, 1.2], [0.96, 1.21], [0.96, 1.27], [1.04, 1.29], [1.04, 1.34]], 44), marble)
    .add(lathe([[1.06, 1.33], [0.09, 2.02], [0.05, 2.06], [0.08, 2.12], [0, 2.2]], 44), roof)
    .box(0.36, 0.78, 0.06, dark, 0, 0.12, 0.865).box(0.5, 0.08, 0.1, marble, 0, 0.9, 0.87)
  for (const s of [-1, 1]) p.box(0.06, 0.78, 0.1, marble, s * 0.21, 0.12, 0.865)
  for (const angle of [-1.1, -0.6, 0.6, 1.1]) p.box(0.14, 0.22, 0.05, dark, Math.sin(angle) * 0.865, 0.72, Math.cos(angle) * 0.865, { ry: angle })
  return p.done()
}

/** 名祖英雄碑：十位部族英雄的銅像，基座就是全城的公告欄 */
function heroes() {
  const p = site('heroes', EAST)
  p.box(1.8, 0.06, 0.4, marble, 0, 0, 0).box(1.7, 0.42, 0.26, marble, 0, 0.06, 0).box(1.76, 0.06, 0.32, marble, 0, 0.48, 0)
  row(10, -0.68, 0.68, (x) => statue(p, x, 0.54, 0, 0.44, 0.2 * Math.sin(x * 9)))
  for (const side of [-1, 1]) {
    row(6, -0.7, 0.7, (x) => {
      p.box(0.2, 0.26, 0.012, marble, x, 0.14, side * 0.136, { shade: 1.1 })
      for (let i = 0; i < 4; i++) p.box(0.14, 0.009, 0.01, dark, x, 0.19 + i * 0.05, side * 0.142)
    })
  }
  return p.done()
}

/** 南柱廊：雙排柱，後面一長排房間，朝北 */
function south() {
  const p = site('south', Math.PI), floor = 0.12, h = 1.02
  p.box(7.84, 0.06, 1.48, marble, 0, 0, 0).box(7.76, floor, 1.4, marble, 0, 0, 0)
  row(28, -3.72, 3.72, (x) => doric(p, x, floor, 0.62, h, 0.05, 14))
  row(14, -3.6, 3.6, (x) => doric(p, x, floor, 0.3, h, 0.04, 10))
  p.box(7.7, h, 0.08, ashlar, 0, floor, 0, { shade: 0.84 }).box(7.7, h, 0.08, ashlar, 0, floor, -0.64)
  for (const s of [-1, 1]) p.box(0.08, h, 1.32, ashlar, s * 3.82, floor, 0)
  row(15, -3.55, 3.55, (x) => p.box(0.17, 0.72, 0.02, dark, x, floor, 0.05))
  const y = frieze(p, { width: 7.72, depth: 1.36, y: floor + h, height: 0.22 }, 0.22)
  ridge(p, { width: 7.84, depth: 1.46, y, height: 0.36 })
  return p.done()
}

/** 赫菲斯托斯神殿：六柱乘十三柱，站在山丘上，朝東。工匠之神的家。 */
function hephaistos() {
  const p = site('hephaistos', EAST), hill = 0.62, floor = hill + 0.12, h = 0.96, r = 0.062
  for (let i = 0; i < 4; i++) { // 山丘用地面的材質：壓平時就是地圖上的等高線
    const size = 1 - i * 0.075
    const terrace = new CylinderGeometry(0.97, 1, hill / 4, 56, 1).scale(1.92 * size, 1, 2.2 * size)
    const normal = terrace.getAttribute('normal')
    for (let j = 0; j < normal.count; j++) normal.setXYZ(j, normal.getX(j) * 0.2, 1, normal.getZ(j) * 0.2)
    p.add(terrace, ground, 0, (hill / 4) * (i + 0.5), 0)
  }
  for (let i = 0; i < 3; i++) p.box(1.62 - i * 0.08, 0.04, 3.1 - i * 0.08, marble, 0, hill + i * 0.04, 0)
  for (const s of [-1, 1]) {
    row(6, -0.64, 0.64, (x) => doric(p, x, floor, s * 1.38, h, r, 18))
    row(11, -1.15, 1.15, (z) => doric(p, s * 0.64, floor, z, h, r, 16))
  }
  p.box(0.84, h, 1.9, ashlar, 0, floor, -0.05, { shade: 0.86 }).box(0.34, 0.76, 0.03, dark, 0, floor, 0.91)
  const y = frieze(p, { width: 1.44, depth: 2.92, y: floor + h, height: 0.26 }, 0.13)
  pediment(p, { width: 1.6, depth: 3.08, y, height: 0.34 })
  return p.done()
}

type Houses = { from: Point; to: Point; height: number; count: number; along?: 'x' | 'y' }
const HOUSES: Houses[] = [
  { from: [152, -2], to: [220, 8], height: 0.9, count: 8 },
  { from: [212, 40], to: [226, 118], height: 0.8, count: 8, along: 'y' },
  { from: [60, 144], to: [180, 156], height: 0.7, count: 12 },
  { from: [-2, 96], to: [32, 124], height: 0.7, count: 4 },
  { from: [0, -4], to: [50, 7], height: 0.8, count: 6 },
  { from: [-30, 0], to: [-6, 130], height: 0.9, count: 11, along: 'y' },
  { from: [100, -18], to: [216, -7], height: 0.9, count: 11 },
  { from: [-56, -10], to: [-36, 140], height: 1.1, count: 10, along: 'y' },
  { from: [0, 7], to: [26, 20], height: 0.6, count: 3 },
]

function houses({ from, to, height, count, along = 'x' }: Houses) {
  return Array.from({ length: count }, (_, i) => {
    const cut = (axis: 0 | 1) => {
      const start = from[axis], size = to[axis] - start
      return along === (axis ? 'y' : 'x') ? [start + (size * i) / count, start + (size * (i + 1)) / count] as const : [start, start + size] as const
    }
    const [x0, x1] = cut(0), [y0, y1] = cut(1)
    const width = (x1 - x0) / 10 - 0.05, depth = (y1 - y0) / 10 - 0.05
    const long = Math.max(width, depth), short = Math.min(width, depth)
    const h = height * (0.75 + 0.5 * Math.abs(Math.sin(i * 7.3 + from[0]))) // 高低不一，但每次都一樣
    const p = new Building(building.city, (x0 + x1) / 2, (y0 + y1) / 2, width < depth ? EAST : 0)
    p.box(long, h, short, city, 0, 0, 0, { shade: 0.92 })
    for (const side of [-1, 1]) {
      for (let k = 0; k < Math.floor(long / 0.4); k++) p.box(0.08, 0.13, 0.01, dark, -long / 2 + 0.22 + k * 0.4, h * 0.6, side * (short / 2 + 0.004), { shade: 0.8 })
      p.add(new BoxGeometry(long + 0.08, 0.035, short * 0.56 + 0.04), roof, 0, h + short * 0.11, side * short * 0.26, { rx: side * 0.42 })
    }
    return p.done()
  })
}

/** 懸鈴木：客蒙在阿哥拉種的樹 */
function tree(p: Building, planX: number, planY: number, size: number, turn: number) {
  const x = worldX(planX), z = worldZ(planY)
  p.add(lathe([[0.05 * size, 0], [0.034 * size, 0.4 * size], [0.03 * size, 0.75 * size]], 8), figure, x, 0, z, { shade: 0.6 })
  for (const [dx, y, dz, radius] of [
    [0, 1.02, 0, 0.34], [0.24, 0.84, 0.08, 0.24], [-0.23, 0.88, 0.05, 0.25], [0.05, 0.8, 0.24, 0.23], [-0.04, 0.84, -0.24, 0.24],
  ] as const) {
    const crown = new IcosahedronGeometry(radius * size, 2), at = crown.getAttribute('position')
    for (let i = 0; i < at.count; i++) {
      const swell = 1 + 0.13 * Math.sin((at.getX(i) * 31) / size + turn) * Math.sin((at.getY(i) * 27) / size + turn * 2) * Math.sin((at.getZ(i) * 29) / size)
      at.setXYZ(i, at.getX(i) * swell, at.getY(i) * swell * 0.86, at.getZ(i) * swell)
    }
    crown.computeVertexNormals()
    p.add(crown, figure, x + dx * size, y * size, z + dz * size, { ry: turn, shade: 0.78 })
  }
}

const TREES = [
  [128, 108, 1, 0], [140, 112, 0.86, 1.3], [112, 113, 0.9, 2.2], [176, 76, 1, 0.7], [188, 92, 0.9, 2.8], [122, 34, 0.9, 1.9],
  [136, 40, 1, 3.4], [168, 50, 1.05, 0.3], [186, 44, 0.9, 1.1], [44, 90, 0.8, 2], [42, 104, 0.9, 0.9], [48, 22, 0.8, 1.6],
] as const
const PEOPLE = [
  [128, 88, 0], [130.5, 89, 2], [104, 44, 1], [118, 84, 3], [144, 92, 2.4], [160, 66, 0.6], [77, 32, 1.1], [75.5, 38, 0.4],
  [77.5, 65, 2.5], [150, 60, 1], [76, 95, 1.2], [79, 118, 0.4],
] as const

/** 不是頁面的部分：彩繪柱廊、十二神祭壇、街區、樹、人 */
function surroundings() {
  const painted = new Building(building.city, 124, 7)
  painted.box(3.66, 0.12, 0.96, marble, 0, 0, 0).box(3.5, 1, 0.08, ashlar, 0, 0.12, -0.42)
  for (const s of [-1, 1]) painted.box(0.08, 1, 0.86, ashlar, s * 1.74, 0.12, 0)
  row(14, -1.58, 1.58, (x) => doric(painted, x, 0.12, 0.38, 1, 0.048, 12))
  const y = frieze(painted, { width: 3.58, depth: 0.9, y: 1.12, height: 0.22 }, 0.24, ['front'])
  ridge(painted, { width: 3.68, depth: 1, y, height: 0.3 })

  const p = new Building(building.city, 110, 75)
  p.box(0.46, 0.08, 0.46, marble, bustStand.x, 0, bustStand.z).box(0.3, 0.82, 0.3, marble, bustStand.x, 0.08, bustStand.z)
    .box(0.36, 0.08, 0.36, marble, bustStand.x, 0.9, bustStand.z)
    .box(0.24, 0.1, 0.5, ashlar, worldX(74), 0, worldZ(11.5)) // 王者柱廊門前，執政官宣誓的石頭
  const altarX = worldX(98.5), altarZ = worldZ(31.5)
  p.box(0.92, 0.05, 0.92, marble, altarX, 0, altarZ).box(0.34, 0.26, 0.22, marble, altarX, 0.05, altarZ)
  for (const s of [-1, 1]) {
    for (const at of [-0.42, -0.21, 0, 0.21, 0.42]) {
      if (s > 0 && at === 0) continue // 入口
      p.box(0.05, 0.24, 0.05, marble, altarX + s * 0.42, 0.05, altarZ + at).box(0.05, 0.24, 0.05, marble, altarX + at, 0.05, altarZ + s * 0.42)
    }
    p.box(0.9, 0.04, 0.05, marble, altarX, 0.29, altarZ + s * 0.42)
  }
  for (const [x, planY, size, turn] of TREES) tree(p, x, planY, size, turn)
  for (const [x, planY, turn] of PEOPLE) statue(p, worldX(x), 0, worldZ(planY), 0.21, turn)
  return merge([...HOUSES.flatMap(houses), painted.done(), p.done()])
}

export function buildAgora(): Record<Part, BufferGeometry> {
  const floor = tag(new PlaneGeometry(90, 70).rotateX(-Math.PI / 2), ground, 1, building.ground)
  return {
    ground: floor, metroon: metroon(), heroes: heroes(), zeus: zeus(), basileios: basileios(),
    south: south(), hephaistos: hephaistos(), tholos: tholos(), city: surroundings(),
  }
}
