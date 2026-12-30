import { memo } from 'react'
import type { Foliage } from '@/features/chat/olive-drawing'
import type { Branch, Drawing } from '@/features/chat/olive-scene'

const WOOD: Record<Branch['wood'], string> = { branch: 'fill-paper-lit', root: 'fill-paper', scenario: 'fill-surface' }

/** 依資料畫出的橄欖樹。只是裝飾：意思都寫在卡片上。 */
export const OliveTree = memo(function OliveTree({ scene }: { scene: Drawing }) {
  const [x, y] = scene.origin
  return (
    <svg aria-hidden="true" width={scene.width} height={scene.height} className="pointer-events-none absolute inset-0 fill-none">
      <g transform={`translate(${x} ${y})`}>
        <rect className="fill-paper-lit" x={-x} y={scene.soil.y} width={scene.width} height={scene.height - y - scene.soil.y} />
        <path className="stroke-ink" strokeWidth={1.6} d={scene.soil.line} />
        <path className="stroke-ink" strokeWidth={0.8} strokeLinecap="round" d={scene.soil.grass} />
        {scene.seed ? <path className="fill-paper stroke-ink" strokeWidth={1.6} d={scene.seed} /> : null}
        <Branches branches={scene.branches} />
        <Leaves foliage={scene.faintLeaves} faint />
        <g data-growing="">
          <Branches branches={scene.growing} />
          <path className="fill-paper-lit stroke-ink" strokeWidth={1.2} d={scene.knots} />
          <path className="stroke-ink" strokeWidth={1.6} d={scene.ropes} />
          <path className="stroke-ink-soft" strokeWidth={1.1} strokeLinecap="round" d={scene.rootlets} />
          <Leaves foliage={scene.leaves} />
          <path className="stroke-caeruleum" strokeWidth={1.3} d={scene.budStems} />
          <path className="fill-caeruleum-wash stroke-caeruleum" strokeWidth={1.2} d={scene.budHeads} />
        </g>
        {scene.turn ? (
          <g data-turn="" className={scene.turn.faint ? 'fill-ink-faint stroke-ink-faint' : 'fill-chalk stroke-chalk'}>
            <path strokeWidth={3} strokeLinecap="round" d={scene.turn.shaft} />
            <path strokeWidth={1.5} strokeLinejoin="round" d={scene.turn.head} />
          </g>
        ) : null}
      </g>
    </svg>
  )
})

/** 先畫全部的外框，再鋪木色，最後刻木紋；枝幹接合的地方才不會有線。 */
function Branches({ branches }: { branches: Branch[] }) {
  return (
    <>
      {branches.map((branch) => branch.wood === 'scenario' ? (
        <path key={branch.key} className="stroke-chalk" strokeWidth={branch.tone === 'focus' ? 4 : 1.6} strokeDasharray="7 5" d={branch.outline} />
      ) : (
        <path key={branch.key} strokeLinejoin="round" strokeWidth={branch.tone === 'focus' ? 5 : 3} d={branch.outline}
          className={branch.tone === 'focus' ? 'stroke-chalk' : branch.tone === 'faint' ? 'stroke-ink-faint' : 'stroke-ink'} />
      ))}
      {branches.map((branch) => <path key={branch.key} className={WOOD[branch.wood]} d={branch.outline} />)}
      {branches.map((branch) => branch.wood === 'scenario' ? null : (
        <path key={branch.key} className={branch.tone === 'faint' ? 'stroke-ink-faint' : 'stroke-ink'} strokeWidth={0.9} strokeLinecap="round" d={branch.grain} />
      ))}
    </>
  )
}

function Leaves({ foliage, faint = false }: { foliage: Foliage; faint?: boolean }) {
  return (
    <>
      <path className={faint ? 'stroke-ink-faint' : 'stroke-ink'} strokeWidth={1} d={foliage.twigs} />
      {foliage.layers.map((layer, index) => (
        <g key={index}>
          <path className={faint ? 'fill-surface stroke-ink-faint' : 'fill-aerugo-wash stroke-aerugo'} strokeWidth={1.1} d={layer.blades} />
          <path className={faint ? 'stroke-ink-faint' : 'stroke-aerugo'} strokeWidth={0.6} d={layer.veins} />
        </g>
      ))}
    </>
  )
}
