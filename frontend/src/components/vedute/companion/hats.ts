import { Matrix4, Vector3, type Group } from 'three'
import { cord, group, oval, sides, type Triple } from './shapes'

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
