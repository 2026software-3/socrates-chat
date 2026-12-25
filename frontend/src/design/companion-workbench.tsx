import { useState } from 'react'
import { Companion } from '@/components/vedute/companion/companion'
import { defaultOutfit, partIds, slots, type Outfit } from '@/components/vedute/companion/parts-index'
import { Select } from '@/components/vedute/select'

const slotLabels = { clothes: '衣服', shoes: '鞋子', accessory: '配件', hat: '帽子' }

/** Development page for trying parts together: `/__design/companion`. Not part of the production build. */
export function CompanionWorkbench() {
  const [outfit, setOutfit] = useState<Outfit>(defaultOutfit)
  return (
    <main className="mx-auto max-w-3xl space-y-4 p-4">
      <h1 className="type-h1">3D 蘇格拉底部件</h1>
      <Companion outfit={outfit} />
      <div className="grid gap-3 md:grid-cols-4">
        {slots.map((slot) => (
          <Select key={slot} label={slotLabels[slot]} value={outfit[slot] ?? 'none'}
            options={[...partIds[slot].map((id) => ({ value: id, label: id })), { value: 'none', label: '（空）' }]}
            onValueChange={(id) => setOutfit((current) => ({ ...current, [slot]: id === 'none' ? null : id }))} />
        ))}
      </div>
    </main>
  )
}
