import { BufferGeometry, PerspectiveCamera, Scene, Vector3, type Color, type Mesh, type ShaderMaterial } from 'three'
import { createCompanion } from '@/components/vedute/companion/model'
import { material, merge, tag } from './masonry'

/** 模型腳底的高度與身高 */
const SOLE = 0.2, HEIGHT = 4.52
/** 在版畫裡只剩白底和墨線；這幾種顏料本來就深，留住多少光寫在這裡 */
const SHADES: Record<string, number> = { iris: 0.3, ink: 0.1, softInk: 0.2, crease: 0.35, sage: 0.86, leather: 0.74, strap: 0.82, gold: 0.88 }
/** 影子用的編號，一直是站直的 */
export const GUIDE_ID = 9

/** 帶路的蘇格拉底：和系統內同一個 3D 角色，去掉淡彩，只留墨線 */
export function createGuide(color: (token: string) => string) {
  const light = new Vector3()
  const companion = createCompanion({ light, color })
  const { root } = companion
  const scene = new Scene().add(root)
  const eye = new PerspectiveCamera()
  root.rotation.y = 0
  root.updateMatrixWorld(true)

  const solids: BufferGeometry[] = []
  for (const mesh of root.getObjectsByProperty('isMesh', true) as Mesh<BufferGeometry, ShaderMaterial>[]) {
    const { wash, hem } = mesh.material.uniforms as { wash?: { value: Color }; hem?: { value: Color } }
    wash?.value.setScalar(SHADES[mesh.name] ?? 1)
    hem?.value.setScalar(0.3)
    if (mesh.name === 'outline' || mesh.name === 'blush') continue
    const solid = new BufferGeometry()
    solid.setAttribute('position', mesh.geometry.getAttribute('position').clone())
    solid.setAttribute('normal', mesh.geometry.getAttribute('normal').clone())
    solid.setIndex(mesh.geometry.index)
    solids.push(tag(solid, material.figure, 1, GUIDE_ID).applyMatrix4(mesh.matrixWorld))
  }
  const pose = { x: 0, z: 0, height: 1, turn: 0, lean: 0 }

  return {
    pose,
    scene,
    eye,
    /** 投影子用的實心身體 */
    body: merge(solids),
    /** 把身體放到現在的位置 */
    place(body: Mesh) {
      const scale = pose.height / HEIGHT
      body.position.set(pose.x, -SOLE * scale, pose.z)
      body.scale.setScalar(scale)
      body.rotation.set(0, pose.turn, pose.lean)
    },
    /** 把鏡頭換算到角色的尺寸 */
    look(camera: PerspectiveCamera) {
      const scale = pose.height / HEIGHT
      eye.copy(camera)
      eye.near = camera.near / scale
      eye.far = camera.far / scale
      eye.position.copy(camera.position).sub(new Vector3(pose.x, -SOLE * scale, pose.z)).divideScalar(scale)
      root.rotation.set(0, pose.turn, pose.lean)
      light.set(-0.72, 1, 0.68).normalize().applyAxisAngle(eye.up, Math.atan2(eye.position.x, eye.position.z))
    },
    dispose() {
      companion.dispose()
    },
  }
}
