import { BufferAttribute, BufferGeometry } from 'three'
import socrates from '@/assets/entry/socrates-bust.bin?url'
import { building } from './agora'
import { material, tag } from './masonry'

/**
 * 古典胸像：公有領域的 3D 掃描（來源見 src/assets/entry/README.md），簡化後以 16 位元座標存成二進位檔。
 * 檔頭四個 uint32：頂點數、索引數、兩個保留；接著是座標、索引、每個頂點的環境遮蔽。
 */
export async function loadBust() {
  const response = await fetch(socrates)
  if (!response.ok) throw new Error(`Bust not loaded: ${response.status}`)
  const buffer = await response.arrayBuffer()
  const [vertices = 0, indices = 0] = new Uint32Array(buffer, 0, 4)
  const packed = new Uint16Array(buffer, 16, vertices * 3)
  const position = new Float32Array(vertices * 3)
  for (let i = 0; i < vertices * 3; i += 3) position.set([packed[i]! / 65535, packed[i + 2]! / 65535, -packed[i + 1]! / 65535], i)
  const occlusion = new Uint8Array(buffer, 16 + vertices * 6 + indices * 2, vertices)

  const bust = new BufferGeometry()
  bust.setAttribute('position', new BufferAttribute(position, 3))
  bust.setIndex(new BufferAttribute(new Uint16Array(buffer, 16 + vertices * 6, indices), 1))
  bust.computeVertexNormals()
  bust.computeBoundingBox()
  const { min, max } = bust.boundingBox!
  const scale = 0.62 / (max.y - min.y)
  bust.translate(-(min.x + max.x) / 2, -min.y, -(min.z + max.z) / 2).scale(scale, scale, scale)
  const meta = tag(bust, material.figure, 1, building.city).getAttribute('meta')
  for (let i = 0; i < vertices; i++) meta.setY(i, 0.45 + 0.68 * (occlusion[i]! / 255) ** 1.4)
  return bust
}
