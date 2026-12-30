import { act, fireEvent, render, screen, waitFor } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { Pencil } from 'lucide-react'
import { Dialog } from 'radix-ui'
import { useRef } from 'react'
import { MemoryRouter, Link } from 'react-router'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { Button } from './button'
import { MoreMenu } from './more-menu'

const tooltips = () => [...document.querySelectorAll('[data-vedute-icon-tooltip]')]
const names = () => tooltips().map((el) => el.textContent)

// 停留時間用假計時器推進，不靠真的等待。
beforeEach(() => vi.useFakeTimers({ shouldAdvanceTime: true }))
afterEach(() => vi.useRealTimers())
// happy-dom 沒有版面，定位元件會當成按鈕已捲出畫面而停用指標事件，所以略過 user-event 的檢查；真實行為由 e2e 驗證。
const setup = () => userEvent.setup({ advanceTimers: vi.advanceTimersByTime, pointerEventsCheck: 0 })
const wait = (ms: number) => act(() => vi.advanceTimersByTimeAsync(ms))

const icon = <Pencil aria-hidden="true" />

describe('icon button tooltip', () => {
  it('shows the accessible name after the pointer rests on the button and hides it on leave', async () => {
    const user = setup()
    render(<Button variant="icon" aria-label="編輯">{icon}</Button>)
    const button = screen.getByRole('button', { name: '編輯' })
    await user.hover(button)
    expect(names()).toEqual([])
    await wait(600)
    expect(names()).toEqual(['編輯'])
    await user.unhover(button)
    await wait(600)
    expect(names()).toEqual([])
  })

  it('does not repeat the name to assistive technology', async () => {
    const user = setup()
    render(<Button variant="icon" aria-label="編輯">{icon}</Button>)
    await user.tab()
    expect(names()).toEqual(['編輯'])
    expect(tooltips()[0]).toHaveAttribute('aria-hidden', 'true')
    expect(screen.getByRole('button')).not.toHaveAttribute('aria-describedby')
    expect(screen.getByRole('button')).not.toHaveAttribute('title')
  })

  it('stays open while the pointer is on the tooltip', async () => {
    const user = setup()
    render(<Button variant="icon" aria-label="編輯">{icon}</Button>)
    await user.hover(screen.getByRole('button'))
    await wait(600)
    await user.hover(tooltips()[0]!)
    await wait(5000)
    expect(names()).toEqual(['編輯'])
    await user.unhover(tooltips()[0]!)
    await wait(600)
    expect(names()).toEqual([])
  })

  it('shows on keyboard focus, closes with Escape and on blur', async () => {
    const user = setup()
    render(<><Button variant="icon" aria-label="編輯">{icon}</Button><Button variant="icon" aria-label="刪除">{icon}</Button></>)
    await user.tab()
    expect(names()).toEqual(['編輯'])
    await user.keyboard('{Escape}')
    expect(names()).toEqual([])
    expect(screen.getByRole('button', { name: '編輯' })).toHaveFocus()
    await user.tab()
    expect(names()).toEqual(['刪除'])
    await user.tab()
    expect(names()).toEqual([])
  })

  it('keeps the tooltip opened by keyboard focus when the pointer passes over, and shows one at a time', async () => {
    const user = setup()
    render(<><Button variant="icon" aria-label="編輯">{icon}</Button><Button variant="icon" aria-label="刪除">{icon}</Button></>)
    await user.tab()
    const [edit, remove] = screen.getAllByRole('button')
    await user.hover(edit!)
    await user.unhover(edit!)
    await wait(600)
    expect(names()).toEqual(['編輯'])
    await user.hover(remove!)
    await wait(600)
    expect(names()).toEqual(['刪除'])
  })

  it('ignores programmatic focus', () => {
    render(<Button variant="icon" aria-label="編輯">{icon}</Button>)
    act(() => screen.getByRole('button').focus())
    expect(names()).toEqual([])
  })

  it('ignores touch and still handles the tap', async () => {
    const user = setup()
    const onClick = vi.fn()
    render(<Button variant="icon" aria-label="編輯" onClick={onClick}>{icon}</Button>)
    const button = screen.getByRole('button')
    fireEvent.pointerMove(button, { pointerType: 'touch' })
    await user.pointer({ keys: '[TouchA]', target: button })
    await wait(600)
    expect(onClick).toHaveBeenCalledTimes(1)
    expect(names()).toEqual([])
  })

  it('hides on click and does not come back until the pointer returns', async () => {
    const user = setup()
    const onClick = vi.fn()
    render(<Button variant="icon" aria-label="編輯" onClick={onClick}>{icon}</Button>)
    const button = screen.getByRole('button')
    await user.hover(button)
    await wait(600)
    await user.click(button)
    await wait(600)
    expect(onClick).toHaveBeenCalledTimes(1)
    expect(names()).toEqual([])
  })

  it('leaves buttons with visible text alone', async () => {
    const user = setup()
    render(<Button aria-label="編輯活動">編輯</Button>)
    await user.tab()
    await user.hover(screen.getByRole('button'))
    await wait(600)
    expect(names()).toEqual([])
  })

  it('closes the dialog with a single Escape and stays hidden when focus returns', async () => {
    const user = setup()
    render(
      <Dialog.Root>
        <Dialog.Trigger asChild><Button variant="icon" aria-label="打開">{icon}</Button></Dialog.Trigger>
        <Dialog.Portal>
          <Dialog.Content aria-describedby={undefined}>
            <Dialog.Title>視窗</Dialog.Title>
            <Dialog.Close asChild><Button variant="icon" aria-label="關閉">{icon}</Button></Dialog.Close>
            <Button variant="icon" aria-label="說明">{icon}</Button>
          </Dialog.Content>
        </Dialog.Portal>
      </Dialog.Root>,
    )
    const trigger = screen.getByRole('button', { name: '打開' })
    expect(trigger).toHaveAttribute('data-state', 'closed')
    await user.tab()
    await user.keyboard('{Enter}')
    expect(await screen.findByRole('dialog')).toBeInTheDocument()
    expect(trigger).toHaveAttribute('data-state', 'open')
    expect(names()).toEqual([])
    await user.tab()
    expect(names()).toEqual(['說明'])
    await user.keyboard('{Escape}')
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull())
    await waitFor(() => expect(trigger).toHaveFocus())
    expect(names()).toEqual([])
  })

  it('keeps the menu trigger working', async () => {
    const user = setup()
    const onSelect = vi.fn()
    render(<MoreMenu label="更多操作" items={[{ label: '刪除', icon: Pencil, onSelect }]} />)
    const trigger = screen.getByRole('button', { name: '更多操作' })
    await user.hover(trigger)
    await wait(600)
    expect(names()).toEqual(['更多操作'])
    expect(trigger).toHaveAttribute('data-state', 'closed')
    await user.click(trigger)
    expect(trigger).toHaveAttribute('data-state', 'open')
    // 選單開著時移回按鈕，也不要蓋住選單
    await user.unhover(trigger)
    fireEvent.pointerMove(trigger, { pointerType: 'mouse' })
    await wait(600)
    expect(names()).toEqual([])
    await user.click(screen.getByRole('menuitem', { name: '刪除' }))
    expect(onSelect).toHaveBeenCalledTimes(1)
  })

  it('passes refs through and works on asChild links', async () => {
    const user = setup()
    let node: HTMLButtonElement | null = null
    function Probe() {
      const ref = useRef<HTMLButtonElement>(null)
      return (
        <Button ref={ref} asChild variant="icon" aria-label="查看結果" onClick={() => { node = ref.current }}>
          <Link to="/results">{icon}</Link>
        </Button>
      )
    }
    render(<MemoryRouter><Probe /></MemoryRouter>)
    const link = screen.getByRole('link', { name: '查看結果' })
    await user.tab()
    expect(names()).toEqual(['查看結果'])
    await user.click(link)
    expect(node).toBe(link)
  })
})
