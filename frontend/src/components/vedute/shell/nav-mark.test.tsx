import { fireEvent, render, screen, within } from '@testing-library/react'
import { MemoryRouter, useLocation } from 'react-router'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import { I18nProvider } from '@/i18n'
import { AREAS_BY_ROLE } from './areas'
import { LegendList } from './sidebar'
import { TabBar } from './tab-bar'

const areas = AREAS_BY_ROLE.teacher
let reduced: boolean
let progress: number | null
let moves: Keyframe[][]

function Menus() {
  const { pathname } = useLocation()
  const current = areas.find((area) => area.to === pathname)
  return (
    <>
      <LegendList areas={areas} currentAreaId={current?.id} navLabel="選單" />
      <TabBar role="teacher" areas={areas} currentArea={current} sheetOpen={false} onOpenSheet={() => {}} />
    </>
  )
}

const open = () => render(<I18nProvider initial="zh-TW"><MemoryRouter initialEntries={[areas[0]!.to]}><Menus /></MemoryRouter></I18nProvider>)
const menu = () => within(screen.getByRole('navigation', { name: '選單' })).getAllByRole('link')

beforeEach(() => {
  reduced = false
  progress = null
  moves = []
  vi.stubGlobal('matchMedia', () => ({ matches: reduced, addEventListener() {}, removeEventListener() {} }))
  // Every item is 50 tall and 100 wide, in the order of its list
  vi.spyOn(Element.prototype, 'getBoundingClientRect').mockImplementation(function (this: Element) {
    const row = this.closest('li') ?? this
    const index = Array.from(row.parentElement?.children ?? []).indexOf(row)
    return new DOMRect(index * 100, index * 50, 100, 50)
  })
  Element.prototype.animate = ((frames: Keyframe[]) => {
    moves.push(frames)
    return { cancel() {}, effect: { getComputedTiming: () => ({ progress }) } }
  }) as unknown as Element['animate']
  return () => {
    vi.unstubAllGlobals()
    vi.restoreAllMocks()
    Reflect.deleteProperty(Element.prototype, 'animate')
  }
})

describe('the mark of the current page', () => {
  it('stays still at first, then slides from the previous item in both menus', () => {
    open()
    expect(moves).toHaveLength(0)
    fireEvent.click(menu()[1]!)
    expect(menu()[1]).toHaveAttribute('aria-current', 'page')
    expect(moves.map(([from]) => from!.transform)).toEqual(['translate(-100px, -50px)', 'translate(-100px, -50px)'])
  })

  it('continues from where it is when another page is chosen quickly', () => {
    open()
    fireEvent.click(menu()[1]!)
    progress = 0.5
    fireEvent.click(menu()[0]!)
    // Halfway back to the first item, not all the way from the second
    expect(moves.at(-1)![0]!.transform).toBe('translate(50px, 25px)')
  })

  it('is at the new item at once with reduced motion', () => {
    reduced = true
    open()
    fireEvent.click(menu()[1]!)
    expect(menu()[1]).toHaveAttribute('aria-current', 'page')
    expect(moves).toHaveLength(0)
  })
})
