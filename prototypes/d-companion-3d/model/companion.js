import { Group } from 'three'
import { buildBase, headCenter, headScale } from './base.js'
import { buildAccessory } from './accessories.js'
import { buildClothes } from './clothes.js'
import { buildShoes } from './shoes.js'
import { disposeTree, group } from './shapes.js'

export const catalog = {
  clothes: [
    { id: 'robe_classic', name: '古典長袍' },
    { id: 'robe_trim', name: '金邊禮袍' },
    { id: 'top_06', name: '休閒西裝' },
    { id: null, name: '素色底衣', temporary: true },
  ],
  shoes: [
    { id: 'sandals', name: '涼鞋' },
    { id: 'sneakers', name: '運動鞋' },
    { id: null, name: '赤腳', temporary: true },
  ],
  accessory: [
    { id: 'round', name: '復古圓框' },
    { id: 'sunglasses', name: '經典墨鏡' },
    { id: 'hoop', name: '圓圈耳環' },
    { id: null, name: '不配戴' },
  ],
  hat: [{ id: null, name: '不配戴' }],
}
export const defaults = { clothes: 'robe_classic', shoes: 'sandals', accessory: null, hat: null }
const builders = { clothes: buildClothes, shoes: buildShoes, accessory: buildAccessory }

export function createCompanion({ decorate, outfit = defaults } = {}) {
  const root = new Group()
  root.rotation.y = -0.12
  const slots = {
    base: group(root),
    shoes: group(root),
    clothes: group(root),
    accessory: group(root, headCenter, null, headScale),
    hat: group(root, [0, 4.68, 0]),
  }
  for (const [key, node] of Object.entries(slots)) node.name = key
  slots.base.userData.part = true
  buildBase(slots.base)
  decorate?.(slots.base)
  const selected = {}
  function equip(key, id) {
    if (!Object.hasOwn(catalog, key) || !catalog[key].some((item) => item.id === id)) {
      throw new RangeError('無效的部件或槽位')
    }
    if (selected[key] === id) return
    const slot = slots[key]
    disposeTree(slot)
    slot.clear()
    selected[key] = id
    if (id === null && (key === 'accessory' || key === 'hat')) return
    const part = group(slot)
    part.name = id ?? 'placeholder'
    part.userData.part = true
    builders[key](part, id)
    decorate?.(part)
  }
  for (const [key, id] of Object.entries(outfit)) equip(key, id)
  return { root, slots, selected, equip, dispose: () => disposeTree(root) }
}
