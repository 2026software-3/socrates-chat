import type { ReactNode } from 'react'
import { cn } from 'cn'
import { AVENUE, BLOCKS, HILL, LABELS, PLAN, places, sites } from '../entry/plan'
import type { BuildingId, ShellArea } from './areas'

/** 在 from 與 to 之間等距放 count 個 */
function spread(count: number, from: number, to: number): number[] {
  return Array.from({ length: count }, (_, i) => Number((from + ((to - from) * i) / (count - 1)).toFixed(1)))
}

const alongX = (count: number, from: number, to: number, y: number) => spread(count, from, to).map((x) => [x, y] as const)
const alongY = (count: number, from: number, to: number, x: number) => spread(count, from, to).map((y) => [x, y] as const)

type Geometry = {
  /** 外牆 */
  outline: ReactNode
  /** 打開時看到的柱子（heroes 是十位英雄的銅像） */
  columns: ReadonlyArray<readonly [x: number, y: number]>
  /** 打開時看到的隔牆 */
  walls?: string
}

/** 和入口的 3D 模型（entry/agora.ts）同一組位置與大小 */
const GEOMETRY: Record<BuildingId, Geometry> = {
  south: {
    outline: <rect x="79" y="125" width="78" height="14" />,
    columns: [...alongX(20, 81, 155, 126.8), ...alongX(10, 84, 152, 129.6)],
    walls: `M79 132.2h78${spread(14, 84.2, 151.8).map((x) => `M${x} 132.2v6.8`).join('')}`,
  },
  tholos: {
    outline: <circle cx="58" cy="111" r="9.5" />,
    columns: [[63.6, 111], [60.8, 115.8], [55.2, 115.8], [52.4, 111], [55.2, 106.2], [60.8, 106.2]],
  },
  zeus: {
    outline: <path d="M54.5 28h17.5v10h-5.5v22h5.5v10h-17.5z" />,
    columns: [...alongY(4, 29.8, 36.2, 70.4), ...alongY(4, 61.8, 68.2, 70.4), ...alongY(8, 39.6, 58.4, 65), ...alongY(7, 32, 66, 60)],
  },
  heroes: {
    outline: <rect x="82" y="98" width="4" height="18" />,
    columns: alongY(10, 99.4, 114.6, 84),
  },
  hephaistos: {
    outline: <rect x="10" y="52.5" width="30" height="15" />,
    columns: [...alongX(11, 12, 38, 54.4), ...alongX(11, 12, 38, 65.6), ...alongY(4, 56.6, 63.4, 12), ...alongY(4, 56.6, 63.4, 38)],
    walls: 'M16 56.8h18v6.4H16z',
  },
  metroon: {
    outline: <rect x="47" y="75" width="22" height="22" />,
    columns: alongY(5, 79.5, 92.5, 67.2),
    walls: 'M63.4 75v8.4M63.4 88.6v8.4',
  },
  basileios: {
    outline: <rect x="60" y="5" width="11" height="20" />,
    columns: [...alongY(7, 6.8, 23.2, 69.6), ...alongY(4, 8.5, 21.5, 65)],
  },
}

export type AgoraPlanProps = {
  areas: ShellArea[]
  currentAreaId?: string
  hoveredBuilding?: BuildingId | null
  onHoverBuilding?: (building: BuildingId | null) => void
  onSelectArea?: (area: ShellArea) => void
  className?: string
}

export function AgoraPlan({
  areas,
  currentAreaId,
  hoveredBuilding,
  onHoverBuilding,
  onSelectArea,
  className,
}: AgoraPlanProps) {
  const byBuilding = new Map(areas.map((a) => [a.building, a]))
  const currentArea = areas.find((a) => a.id === currentAreaId)

  return (
    <svg
      viewBox={`0 0 ${PLAN.width} ${PLAN.height}`}
      aria-hidden="true"
      focusable="false"
      data-passage="plan"
      className={cn('block h-auto w-full select-none', className)}
    >
      <rect x="0.5" y="0.5" width="219" height="149" fill="var(--color-surface)" stroke="var(--color-ink-faint)" />

      <g fill="var(--color-paper-deep)" stroke="var(--color-ink)" strokeWidth="0.5">
        {BLOCKS.map((d) => <path key={d} d={d} />)}
      </g>
      <g fill="none" stroke="var(--color-ink-soft)" strokeWidth="0.4">
        {HILL.map((d) => <path key={d} d={d} />)}
      </g>
      <path d={AVENUE} fill="none" stroke="var(--color-ink-soft)" strokeWidth="0.8" strokeDasharray="2.5 2" />
      {LABELS.map(({ text, x, y, size, gap, turn }) => (
        <text
          key={text}
          transform={`translate(${x} ${y}) rotate(${turn})`}
          fontFamily="var(--font-greek)"
          fontSize={size}
          letterSpacing={gap}
          fill="var(--color-ink-soft)"
        >
          {text}
        </text>
      ))}

      {places.map((place) => {
        const { outline, columns, walls } = GEOMETRY[place]
        const area = byBuilding.get(place)
        return (
          <g
            key={place}
            data-building={place}
            data-here={area && area.id === currentAreaId ? 'true' : undefined}
            className={cn(
              'vedute-plan-bld',
              area && area.id === currentAreaId && 'is-here',
              area && hoveredBuilding === place && 'is-hover',
              !area && 'is-inert',
            )}
            onClick={area && onSelectArea ? () => onSelectArea(area) : undefined}
            onPointerEnter={area && onHoverBuilding ? () => onHoverBuilding(place) : undefined}
            onPointerLeave={area && onHoverBuilding ? () => onHoverBuilding(null) : undefined}
          >
            <g className="vedute-plan-poche">{outline}</g>
            <g className="vedute-plan-open" fill="var(--color-ink)">
              {columns.map(([cx, cy]) => <circle key={`${cx} ${cy}`} cx={cx} cy={cy} r="0.8" />)}
              {walls && <path d={walls} fill="none" stroke="var(--color-ink)" strokeWidth="0.7" />}
            </g>
            {area && (
              <>
                <g className="vedute-plan-rim">{outline}</g>
                <g className="vedute-plan-hit">{outline}</g>
              </>
            )}
          </g>
        )
      })}

      {currentArea && (
        <g
          data-vedute-plan-pin=""
          transform={`translate(${sites[currentArea.building].pin.join(' ')})`}
          className="pointer-events-none"
        >
          <circle r="7" fill="var(--color-paper)" stroke="var(--color-chalk)" strokeWidth="1.2" />
          <text
            fontFamily="var(--font-greek)"
            fontSize="8.5"
            fill="var(--color-chalk)"
            textAnchor="middle"
            dominantBaseline="central"
          >
            {currentArea.numeral}
          </text>
        </g>
      )}

      {/* 北在上 */}
      <path transform="translate(204 24)" d="M0 -9 L3 3 L0 1 L-3 3 Z" fill="var(--color-ink)" />

      {/* 一百希臘尺（Ρ）約 29.6 公尺，平面圖一格一公尺 */}
      <g transform="translate(8 141)" stroke="var(--color-ink)" strokeWidth="0.7">
        <path d="M0 0h29.6M0 -2v4M14.8 -2v4M29.6 -2v4" />
        <text x="32.5" y="2" fontFamily="var(--font-greek)" fontSize="5" stroke="none" fill="var(--color-ink-soft)">
          ΠΟΔΕΣ Ρ
        </text>
      </g>
    </svg>
  )
}
