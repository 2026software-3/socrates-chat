import {
  CatmullRomCurve3,
  Group,
  Mesh,
  MeshStandardMaterial,
  SphereGeometry,
  TorusGeometry,
  TubeGeometry,
  Vector3,
} from 'three'

export const skin = '#dcb28f'
export const sides = [-1, 1]

export function group(parent, position, rotation, scale) {
  const node = new Group()
  if (position) node.position.fromArray(position)
  if (rotation) node.rotation.fromArray(rotation)
  if (scale) node.scale.fromArray(scale)
  parent.add(node)
  return node
}

export function mesh(
  parent,
  geometry,
  color,
  { position, scale, rotation, shadow = false, roughness = 0.68, ...properties } = {},
) {
  const material = new MeshStandardMaterial({ color, roughness, ...properties })
  const node = new Mesh(geometry, material)
  node.castShadow = node.receiveShadow = shadow
  if (position) node.position.fromArray(position)
  if (rotation) node.rotation.fromArray(rotation)
  if (scale) node.scale.fromArray(scale)
  parent.add(node)
  return node
}

// One sphere buffer per independently replaceable part.
const spheres = new WeakMap()
export function oval(parent, color, position, scale, rotation, roughness) {
  let owner = parent
  while (owner.parent && !owner.userData.part) owner = owner.parent
  if (!spheres.has(owner)) spheres.set(owner, new SphereGeometry(1, 32, 24))
  return mesh(parent, spheres.get(owner), color, { position, scale, rotation, roughness, shadow: true })
}

export function ring(parent, color, dimensions, options) {
  return mesh(parent, new TorusGeometry(...dimensions), color, options)
}

export function cord(parent, color, radius, points, { closed = false, metal = false } = {}) {
  const curve = new CatmullRomCurve3(
    points.map((p) => new Vector3(...p)),
    closed,
  )
  return mesh(
    parent,
    new TubeGeometry(curve, 40, radius, 8, closed),
    color,
    metal ? { metalness: 0.55, roughness: 0.28 } : { roughness: 0.7 },
  )
}

export function disposeTree(tree) {
  const buffers = new Set()
  tree.traverse((node) => {
    if (!node.isMesh) return
    buffers.add(node.geometry)
    node.material.dispose()
  })
  for (const buffer of buffers) buffer.dispose()
}
