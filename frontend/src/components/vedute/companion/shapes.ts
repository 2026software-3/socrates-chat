import {
  BufferGeometry, CatmullRomCurve3, Float32BufferAttribute, Group, LatheGeometry, Mesh, SphereGeometry, TorusGeometry, TubeGeometry, Vector2, Vector3,
  type Object3D,
} from 'three'
import type { PigmentName } from './pigments'

export type Triple = [number, number, number]
type Placement = { position?: Triple; rotation?: Triple; scale?: Triple }

export const sides = [-1, 1] as const

function place(node: Object3D, { position, rotation, scale }: Placement) {
  if (position) node.position.fromArray(position)
  if (rotation) node.rotation.fromArray(rotation)
  if (scale) node.scale.fromArray(scale)
}

export function group(parent: Object3D, placement: Placement = {}) {
  const node = new Group()
  place(node, placement)
  parent.add(node)
  return node
}

/** Adds one painted surface. `print` turns the pigment into the engraved material once the part is complete. */
export function mesh(parent: Object3D, geometry: BufferGeometry, pigment: PigmentName, placement: Placement = {}) {
  const node = new Mesh(geometry)
  node.userData.pigment = pigment
  place(node, placement)
  parent.add(node)
  return node
}

export function oval(parent: Object3D, pigment: PigmentName, position: Triple, scale: Triple, rotation?: Triple) {
  // Small details need far fewer triangles than the head and torso.
  const size = Math.max(...scale)
  const segments = size > 0.45 ? 32 : size > 0.25 ? 24 : size > 0.18 ? 20 : 10
  return mesh(parent, new SphereGeometry(1, segments, Math.round(segments * 0.7)), pigment, { position, scale, rotation })
}

export function ring(
  parent: Object3D, pigment: PigmentName, radius: number, thickness: number, placement: Placement = {},
) {
  return mesh(parent, new TorusGeometry(radius, thickness, 6, radius > 0.4 ? 48 : 28), pigment, placement)
}

/** A hollow form turned around the Y axis from [radius, height] points, listed from the inside of its lower edge upwards. */
export function turned(
  parent: Object3D, pigment: PigmentName, profile: [number, number][], placement: Placement = {}, segments = 40,
) {
  return mesh(parent, new LatheGeometry(profile.map(([r, y]) => new Vector2(r, y)), segments), pigment, placement)
}

/** Ruffles a rounded form into tufts. The waves depend only on position, so closed seams stay closed. */
function ruffle(geometry: BufferGeometry, thickness: number) {
  const vertices = geometry.getAttribute('position')
  const normals = geometry.getAttribute('normal')
  const vertex = new Vector3()
  const normal = new Vector3()
  const wave = 2.6 / thickness
  for (let i = 0; i < vertices.count; i++) {
    vertex.fromBufferAttribute(vertices, i)
    const { x, y, z } = vertex
    const tuft = Math.sin(wave * x + 1.3 * Math.sin(wave * z)) + Math.sin(wave * z + 2 * y * wave) + Math.sin(wave * (y - 0.7 * x))
    vertex.addScaledVector(normal.fromBufferAttribute(normals, i), tuft * thickness * 0.07)
    vertices.setXYZ(i, vertex.x, vertex.y, vertex.z)
  }
  return geometry
}

/** A fluffy band around a cuff or hem, lying flat like the hem of a robe. */
export function furBand(parent: Object3D, radius: number, thickness: number, placement: Placement = {}) {
  const band = new TorusGeometry(radius, thickness, 8, radius > 0.4 ? 56 : 32).rotateX(Math.PI / 2)
  return mesh(parent, ruffle(band, thickness), 'fur', placement)
}

/** A fluffy strip through the points. */
export function furStrip(parent: Object3D, thickness: number, points: Triple[]) {
  return mesh(parent, ruffle(new TubeGeometry(curve(points), 24, thickness, 8), thickness), 'fur')
}

export function pompom(parent: Object3D, radius: number, position: Triple) {
  return mesh(parent, ruffle(new SphereGeometry(radius, 20, 14), radius * 0.6), 'fur', { position })
}

/** A hollow sleeve of cloth along a path in the XY plane, from [x, y, radius] stations; `depth` flattens it front to back. */
export function sock(parent: Object3D, pigment: PigmentName, stations: Triple[], depth: number) {
  const path = curve(stations)
  const steps = 24
  const around = 36
  const positions: number[] = []
  const uvs: number[] = []
  const indices: number[] = []
  for (let i = 0; i <= steps; i++) {
    const { x, y, z: radius } = path.getPoint(i / steps)
    const along = path.getTangent(i / steps).setZ(0).normalize()
    for (let j = 0; j <= around; j++) {
      // The seam runs down the back.
      const angle = (2 * Math.PI * j) / around - Math.PI / 2
      const across = radius * Math.cos(angle)
      positions.push(x + along.y * across, y - along.x * across, depth * radius * Math.sin(angle))
      uvs.push(j / around, i / steps)
      const k = i * (around + 1) + j
      if (i < steps && j < around) indices.push(k, k + around + 1, k + 1, k + 1, k + around + 1, k + around + 2)
    }
  }
  const geometry = new BufferGeometry()
  geometry.setAttribute('position', new Float32BufferAttribute(positions, 3))
  geometry.setAttribute('uv', new Float32BufferAttribute(uvs, 2))
  geometry.setIndex(indices)
  geometry.computeVertexNormals()
  return mesh(parent, geometry, pigment)
}

const curve = (points: Triple[], closed = false) => new CatmullRomCurve3(points.map((p) => new Vector3(...p)), closed)

/** An even cord through the points. */
export function cord(parent: Object3D, pigment: PigmentName, radius: number, points: Triple[], closed = false) {
  const steps = Math.min(40, points.length * 5)
  return mesh(parent, new TubeGeometry(curve(points, closed), steps, radius, 6, closed), pigment)
}

/** A stroke through the points that tapers at both ends, like a lock of hair or a drawn crease. */
export function stroke(parent: Object3D, pigment: PigmentName, radius: number, points: Triple[]) {
  const path = curve(points)
  const steps = radius > 0.02 ? 18 : 14
  const around = radius > 0.02 ? 8 : 4
  const tube = new TubeGeometry(path, steps, radius, around)
  const vertices = tube.getAttribute('position')
  const vertex = new Vector3()
  for (let i = 0; i <= steps; i++) {
    const center = path.getPointAt(i / steps)
    const taper = 0.04 + 0.96 * Math.max(0, Math.sin((Math.PI * i) / steps)) ** 0.55
    for (let j = 0; j <= around; j++) {
      const k = i * (around + 1) + j
      vertex.fromBufferAttribute(vertices, k).lerp(center, 1 - taper)
      vertices.setXYZ(k, vertex.x, vertex.y, vertex.z)
    }
  }
  tube.computeVertexNormals()
  return mesh(parent, tube, pigment)
}

/** A flat five-petalled plum blossom facing +Z. `size` is the distance from its heart to the middle of a petal. */
export function blossom(parent: Object3D, petals: PigmentName, heart: PigmentName, size: number) {
  for (let i = 0; i < 5; i++) {
    const a = (i * Math.PI * 2) / 5
    oval(parent, petals, [Math.sin(a) * size, Math.cos(a) * size, 0], [size * 0.52, size * 0.72, size * 0.22], [0, 0, -a])
  }
  oval(parent, heart, [0, 0, size * 0.16], [size * 0.36, size * 0.36, size * 0.2])
}
