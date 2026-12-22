import {
  BufferGeometry,
  Float32BufferAttribute,
  Mesh,
  MeshBasicMaterial,
  Shape,
  SphereGeometry,
} from 'three'
import { cord, group, mesh, oval, sides, skin } from './shapes.js'

const silver = '#d4d0c4'
export const eyeY = 0.05
export const eyeX = 0.35
export const eyeSize = 0.88
export const headCenter = [0, 3.65, 0]
export const headScale = [1.08, 1, 1]
export const ankle = (side) => [side * 0.29, 0, 0]

export function arm(parent, side) {
  return group(parent, [0.64 * side, 2.39, 0], [0, 0, 0.17 * side])
}

// Project eye, nose and lip centres onto the same ellipsoid as the face.
const depth = (x, y) => 0.92 * Math.sqrt(1 - x * x - (y / 1.03) ** 2)

function eye(head, side) {
  const x = side * eyeX
  const socket = group(head, [x, eyeY, depth(x, eyeY)], [0, side * 0.12, 0])
  socket.scale.setScalar(eyeSize)
  oval(socket, '#fff9f0', [0, 0, 0], [0.155, 0.205, 0.045])
  oval(socket, '#685341', [0, 0, 0.041], [0.084, 0.137, 0.03], null, 0.38)
  oval(socket, '#29252b', [0, -0.008, 0.063], [0.043, 0.097, 0.014], null, 0.32)
  oval(socket, '#ffffff', [-0.022, 0.044, 0.078], [0.023, 0.03, 0.009], null, 0.2)
  const brow = group(socket, [0, 0.3, -0.025], [0, 0, -side * 0.17])
  brow.name = 'brow'
  cord(brow, silver, 0.042, [
    [-0.16, -0.008, -0.016],
    [-0.07, 0.02, 0],
    [0.07, 0.02, 0],
    [0.16, -0.008, -0.016],
  ])
}

// Join corresponding samples of two Bézier arcs to form a curved smile.
function smile(head) {
  const half = 0.17
  const arc = (y) =>
    new Shape()
      .moveTo(-half, 0.024)
      .bezierCurveTo(-half * 0.48, y, half * 0.48, y, half, 0.024)
      .getPoints(40)
  const positions = []
  const indices = []
  const top = arc(-0.039)
  const bottom = arc(-0.063)
  for (let i = 0; i < top.length; i++) {
    for (const { x, y } of [top[i], bottom[i]]) {
      positions.push(x, y - 0.43, depth(x, y - 0.43) + 0.008)
    }
    const k = 2 * i
    if (i) indices.push(k - 2, k - 1, k, k, k - 1, k + 1)
  }
  const geometry = new BufferGeometry()
  geometry.setAttribute('position', new Float32BufferAttribute(positions, 3))
  geometry.setIndex(indices)
  head.add(new Mesh(geometry, new MeshBasicMaterial({ color: '#754b46' })))
}

function hairAndBeard(head) {
  const curl = (position, scale, rotation) => oval(head, silver, position, scale, rotation)
  curl([0, -0.01, -0.64], [0.9, 0.74, 0.34])
  for (const s of sides) {
    curl([0.92 * s, 0.16, -0.23], [0.16, 0.4, 0.46], [0, 0, -0.16 * s])
    curl([0.88 * s, -0.15, 0.21], [0.105, 0.22, 0.17])
    for (let i = 0; i < 4; i++) {
      curl([s * (0.92 + 0.025 * Math.sin(1.7 * i)), 0.46 - 0.14 * i, -0.07], [0.11, 0.1, 0.2])
    }
    curl([0.49 * s, -0.51, 0.59], [0.23, 0.39, 0.27], [0, -0.2 * s, -0.22 * s])
    curl([0.3 * s, -0.77, 0.52], [0.29, 0.32, 0.32], [0, 0, -0.25 * s])
    curl([0.16 * s, -0.325, 0.88], [0.2, 0.071, 0.085], [0, 0, -0.18 * s])
    for (let i = 0; i < 3; i++) {
      curl([s * (0.48 - 0.065 * i), -0.61 - 0.15 * i, 0.77 - 0.045 * i], [0.135, 0.16, 0.095])
    }
  }
  curl([0, -0.9, 0.43], [0.4, 0.3, 0.32])
  for (const x of [-0.16, 0, 0.16]) curl([x, -0.96, 0.7], [0.1, 0.15, 0.065])
}

export function buildBase(base) {
  const head = group(base, headCenter, null, headScale)
  head.name = 'face'
  oval(head, skin, [0, 0, 0], [1, 1.03, 0.92])
  for (const s of sides) {
    oval(head, skin, [0.97 * s, -0.02, 0], [0.145, 0.21, 0.135])
    oval(head, '#d8937e', [0.994 * s, -0.02, 0.11], [0.07, 0.12, 0.025])
    mesh(head, new SphereGeometry(1, 24, 16), '#e89987', {
      position: [0.56 * s, -0.27, 0.755],
      rotation: [0, 0.52 * s, 0],
      scale: [0.17, 0.075, 0.016],
      transparent: true,
      opacity: 0.42,
      roughness: 0.85,
      depthWrite: false,
    })
    eye(head, s)
    const hand = arm(base, s)
    oval(hand, skin, [0, -0.74, 0.025], [0.162, 0.24, 0.175])
    oval(hand, skin, [-0.125 * s, -0.73, 0.1], [0.07, 0.11, 0.085])
    oval(group(base, ankle(s)), skin, [0, 0.65, 0], [0.15, 0.36, 0.17])
  }
  const nose = group(head, [0, -0.17, depth(0, -0.17)])
  nose.scale.setScalar(1.35)
  oval(nose, skin, [0, 0, 0.025], [0.115, 0.115, 0.115])
  smile(head)
  hairAndBeard(head)
  oval(base, skin, [0, 2.65, 0], [0.19, 0.24, 0.19])
}
