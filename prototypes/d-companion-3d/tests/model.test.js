import test from 'node:test'
import assert from 'node:assert/strict'
import { engrave } from '../model/engraving.js'
import { Box3 } from 'three'
import { createCompanion, catalog, defaults } from '../model/companion.js'

test('matches the public starting outfit and leaves the crown free', () => {
  const { root, slots } = createCompanion()
  assert.deepEqual(defaults, { clothes: 'robe_classic', shoes: 'sandals', accessory: null, hat: null })
  assert.deepEqual(
    root.children.map((part) => part.name),
    ['base', 'shoes', 'clothes', 'accessory', 'hat'],
  )
  assert.equal(slots.hat.children.length, 0)
  assert.equal(slots.hat.position.y, 4.68)
  assert.deepEqual(
    Object.values(catalog).map((items) => items.length),
    [4, 3, 4, 1],
  )
})

test('changing one slot leaves the other meshes intact and releases replaced geometry', () => {
  const { slots, equip } = createCompanion()
  const sandal = slots.shoes.children[0]
  const robe = slots.clothes.children[0]
  let disposed = false
  robe.getObjectByProperty('isMesh', true).geometry.addEventListener('dispose', () => (disposed = true))
  equip('clothes', 'top_06')
  assert.ok(disposed)
  assert.equal(slots.shoes.children[0], sandal)
  equip('accessory', 'round')
  equip('accessory', 'hoop')
  assert.deepEqual(
    slots.accessory.children.map((item) => item.name),
    ['hoop'],
  )
  assert.throws(() => equip('accessory', ['round', 'hoop']))
  assert.throws(() => equip('hat', 'hoop'))
  assert.throws(() => equip('base', null))
  assert.equal(slots.accessory.children[0].name, 'hoop')
})

for (const decorate of [undefined, engrave]) {
  test(
    (decorate ? 'Print' : 'Original') +
      ': all 48 looks have complete, finite geometry, grounded feet and clearance under the robes',
    () => {
      const { slots, equip, dispose } = createCompanion({ decorate })
      for (const { id: clothes } of catalog.clothes) {
        equip('clothes', clothes)
        for (const { id: shoes } of catalog.shoes) {
          equip('shoes', shoes)
          const feet = new Box3().setFromObject(slots.shoes, true)
          assert.ok(Math.abs(feet.min.y - 0.2) < 0.001)
          const garment = new Box3().setFromObject(slots.clothes, true)
          if (clothes?.startsWith('robe')) assert.ok(garment.min.y > feet.max.y)
          if (clothes === 'top_06' && shoes === 'sandals') {
            const legs = slots.clothes.getObjectsByProperty('name', 'trouser-leg')
            assert.equal(legs.length, 2)
            for (const leg of legs) assert.ok(new Box3().setFromObject(leg, true).min.y > feet.max.y)
          }
          for (const { id } of catalog.accessory) {
            equip('accessory', id)
            assert.equal(slots.accessory.children.length, Number(id !== null))
            for (const part of [slots.base, slots.shoes, slots.clothes, ...(id ? [slots.accessory] : [])]) {
              const bounds = new Box3().setFromObject(part)
              assert.ok([...bounds.min, ...bounds.max].every(Number.isFinite))
            }
          }
        }
      }
      dispose()
    },
  )
}
