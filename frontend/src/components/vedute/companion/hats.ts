import { BoxGeometry, Matrix4, SphereGeometry, SplineCurve, Vector2, Vector3, type BufferGeometry, type Group } from 'three'
import { cord, furBand, group, mesh, oval, pompom, ring, sides, sock, turned, type Triple } from './shapes'

/** Two olive branches that meet over the forehead. The worked example for new parts in README.md. */
export function oliveWreath(part: Group) {
  // Rests on the forehead at the front and clears the hair at the sides and back.
  const at = (side: number, t: number) => {
    const angle = t * Math.PI
    return new Vector3(side * Math.sin(angle) * 0.98, 0.62 + 0.05 * t, Math.cos(angle) * (t < 0.5 ? 0.83 : 0.88))
  }
  for (const s of sides) {
    cord(part, 'bronze', 0.017, Array.from({ length: 9 }, (_, i): Triple => at(s, 0.05 + 0.95 * (i / 8)).toArray()))
    for (let i = 0; i < 12; i++) {
      const t = 0.05 + i * 0.077
      const here = at(s, t)
      // Leaves point toward the forehead, alternating above and below the branch.
      const along = at(s, Math.max(0, t - 0.04)).sub(at(s, t + 0.04)).normalize()
      const out = new Vector3(here.x, 0, here.z).normalize()
      const tip = along.addScaledVector(new Vector3(0, 1, 0), i % 2 ? 0.75 : -0.5).addScaledVector(out, 0.22).normalize()
      const face = out.addScaledVector(tip, -out.dot(tip)).normalize()
      const leaf = group(part, { position: here.addScaledVector(face, 0.02).addScaledVector(tip, 0.1).toArray() })
      leaf.setRotationFromMatrix(new Matrix4().makeBasis(new Vector3().crossVectors(tip, face), tip, face))
      oval(leaf, 'leaf', [0, 0, 0], [0.056, 0.15, 0.018])
    }
    for (const t of [0.16, 0.39, 0.62]) {
      const here = at(s, t)
      oval(part, 'olive', [here.x * 1.06, here.y - 0.07, here.z * 1.06], [0.045, 0.058, 0.045])
    }
  }
}

/** A navy graduation cap with a gold tassel over the wearer's left side. */
export function mortarboard(part: Group) {
  turned(part, 'navy', [[0.8, 0.6], [0.97, 0.57], [0.985, 0.62], [0.95, 0.84], [0.84, 1.06], [0.5, 1.12]], { scale: [1, 1, 0.9] })
  const board = group(part, { position: [0, 1.13, 0], rotation: [-0.1, 0, 0] })
  mesh(board, new BoxGeometry(1.8, 0.065, 1.8), 'navy', { rotation: [0, Math.PI / 4, 0] })
  oval(board, 'gold', [0, 0.05, 0], [0.07, 0.04, 0.07])
  cord(board, 'gold', 0.018, [[0, 0.06, 0], [0.5, 0.05, 0.12], [0.98, 0.05, 0.24], [1.06, -0.02, 0.26], [1.06, -0.2, 0.26]])
  oval(board, 'gold', [1.06, -0.22, 0.26], [0.045, 0.045, 0.045])
  turned(board, 'gold', [[0, -0.5], [0.075, -0.5], [0.06, -0.36], [0.035, -0.23], [0, -0.22]], { position: [1.06, 0, 0.26] }, 12)
}

/** A wide straw hat with a ribbon, pushed back so the brim frames the face. */
export function strawHat(part: Group) {
  const hat = group(part, { position: [0, 0.6, -0.04], rotation: [-0.12, 0, 0], scale: [1, 1, 0.92] })
  // The seam of the turned form faces the back of the head.
  const seam: Triple = [0, Math.PI, 0]
  turned(hat, 'straw', [
    [0.8, 0], [1.05, 0], [1.3, -0.02], [1.5, 0.03], [1.52, 0.06], [1.3, 0.02], [1.05, 0.04], [0.98, 0.07],
  ], { rotation: seam }, 48)
  turned(hat, 'straw', [
    [0.98, 0.04], [0.97, 0.2], [0.94, 0.36], [0.88, 0.5], [0.78, 0.61], [0.63, 0.69], [0.43, 0.74], [0.22, 0.76], [0, 0.765],
  ], { rotation: seam })
  turned(hat, 'sage', [[0.97, 0.07], [1.005, 0.08], [0.985, 0.3], [0.94, 0.31]])
}

/** A red New Year official's cap with short wings and a square-holed coin over the forehead. */
export function fortuneHat(part: Group) {
  const deep: Triple = [1, 1, 0.92]
  turned(part, 'cinnabar', [
    [0.8, 0.6], [0.97, 0.57], [0.99, 0.62], [0.985, 0.73], [0.96, 0.84], [0.91, 0.94], [0.83, 1.02], [0.7, 1.08], [0.5, 1.12], [0, 1.14],
  ], { scale: deep })
  turned(part, 'gold', [[0.98, 0.565], [1.012, 0.575], [1.006, 0.7], [0.98, 0.71]], { scale: deep })
  // The raised back of the cap, edged with a cord. Its lower part would be hidden inside the crown.
  mesh(part, new SphereGeometry(1, 28, 11, 0, Math.PI * 2, 0, 1.9), 'cinnabar', { position: [0, 1.1, -0.26], scale: [0.68, 0.45, 0.46] })
  cord(part, 'gold', 0.022, Array.from({ length: 11 }, (_, i): Triple => {
    const a = (i / 10 - 0.5) * Math.PI * 0.98
    return [Math.sin(a) * 0.685, 1.1 + Math.cos(a) * 0.455, -0.24]
  }))

  const coin = group(part, { position: [0, 0.83, 0.9], rotation: [-0.24, 0, 0] })
  oval(coin, 'gold', [0, 0, 0], [0.18, 0.18, 0.04])
  ring(coin, 'bronze', 0.162, 0.014, { position: [0, 0, 0.022] })
  cord(coin, 'bronze', 0.012, [[-0.05, -0.05, 0.045], [-0.05, 0.05, 0.045], [0.05, 0.05, 0.045], [0.05, -0.05, 0.045]], true)

  for (const s of sides) {
    const wing = group(part, { position: [0.93 * s, 0.86, -0.12], rotation: [0, 0, 0.16 * s] })
    cord(wing, 'gold', 0.026, [[0, 0, 0], [0.12 * s, 0.01, 0], [0.24 * s, 0, 0]])
    mesh(wing, new SphereGeometry(1, 20, 6), 'cinnabar', { position: [0.4 * s, 0, 0], scale: [0.23, 0.115, 0.03] })
    ring(wing, 'gold', 0.115, 0.014, { position: [0.4 * s, 0, 0], scale: [2, 1, 1] })
    oval(wing, 'gold', [0.4 * s, 0, 0.025], [0.045, 0.045, 0.02])
  }
}

/** A navy beret that slouches over the wearer's left side, with a short stalk on top. */
export function beret(part: Group) {
  // The band reaches up into the crown, so no gap opens on the raised side.
  turned(part, 'navy', [[0.86, 0.6], [0.97, 0.57], [1, 0.6], [0.99, 0.74], [0.95, 0.9], [0.86, 1]], { scale: [1, 1, 0.92] })
  const crown = group(part, { position: [0.1, 0.03, -0.05], rotation: [-0.05, 0, -0.13], scale: [1, 1, 0.95] })
  const profile = new SplineCurve([
    [0.9, 0.64], [1.12, 0.7], [1.25, 0.82], [1.2, 0.97], [0.98, 1.09], [0.65, 1.16], [0.3, 1.185], [0, 1.18],
  ].map(([r, y]) => new Vector2(r, y))).getPoints(18)
  turned(crown, 'navy', profile.map(({ x, y }): [number, number] => [Math.max(0, x), y]), {}, 44)
  cord(crown, 'navy', 0.04, [[0, 1.15, 0], [0.01, 1.24, 0], [0.05, 1.32, 0.01]])
}

/** Cloth that folds over lies on the head instead of passing through it. */
function restOnHead(cloth: BufferGeometry, center: Vector3) {
  // The head with room for the tilt of the hat.
  const head = new Vector3(1, 1.03, 0.92).multiplyScalar(1.05)
  const vertices = cloth.getAttribute('position')
  const vertex = new Vector3()
  for (let i = 0; i < vertices.count; i++) {
    vertex.fromBufferAttribute(vertices, i).sub(center).divide(head)
    if (vertex.length() >= 1) continue
    vertex.normalize().multiply(head).add(center)
    vertices.setXYZ(i, vertex.x, vertex.y, vertex.z)
  }
  cloth.computeVertexNormals()
}

/** A red cap with a fur brim. The tip folds over and hangs beside the wearer's left ear. */
export function santaHat(part: Group) {
  const hat = group(part, { position: [0, 0.62, -0.03], rotation: [-0.1, 0, 0] })
  furBand(hat, 0.93, 0.125, { scale: [1, 1, 0.93] })
  const cap = sock(hat, 'cinnabar', [
    [0, 0, 0.95], [0, 0.2, 0.9], [0.04, 0.37, 0.75], [0.2, 0.51, 0.5],
    [0.54, 0.6, 0.31], [0.9, 0.52, 0.22], [1.14, 0.32, 0.15], [1.25, 0.12, 0.1],
  ], 0.93)
  restOnHead(cap.geometry, new Vector3(0, -0.62, 0.03))
  pompom(hat, 0.18, [1.29, 0.01, 0])
}
