import { act, fireEvent, render, screen, waitFor, within } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { useState } from 'react'
import { createMemoryRouter, Link, Outlet, RouterProvider } from 'react-router'
import { afterEach, describe, expect, it, vi } from 'vitest'
import { I18nProvider } from '@/i18n'
import { BookDialog, BookDialogActions } from './book-dialog'
import { ConfirmDialog } from './confirm-dialog'
import { ToastSlot } from './toast'
import { useToast, useToastFor, type ToastApi } from './toast-context'
import { ToastProvider } from './toaster'

let toast: ToastApi
function Capture() {
  toast = useToast()
  return null
}

/** 測試環境不播放動畫：退場由 animationend 結束，這裡用減少動態讓它直接完成。 */
function reduceMotion() {
  vi.stubGlobal('matchMedia', (query: string) => ({
    matches: true, media: query, addEventListener() {}, removeEventListener() {},
  }))
}

function open(children: React.ReactNode = null, accountKey?: string) {
  reduceMotion()
  const tree = (key?: string) => (
    <I18nProvider initial="zh-TW">
      <ToastProvider accountKey={key}><Capture />{children}</ToastProvider>
    </I18nProvider>
  )
  const view = render(tree(accountKey))
  return { ...view, switchAccount: (key?: string) => view.rerender(tree(key)) }
}

const cards = () => [...document.querySelectorAll<HTMLElement>('.vedute-toast')]
const shown = () => cards().map((card) => card.querySelector('p')!.textContent)
const host = () => document.querySelector<HTMLElement>('.vedute-toaster')!

afterEach(() => {
  vi.useRealTimers()
  vi.unstubAllGlobals()
})

describe('shared toast', () => {
  it('stays after the page that raised it is left', async () => {
    reduceMotion()
    const router = createMemoryRouter([{
      element: <><Outlet /><Link to="/b">next</Link></>,
      children: [
        { path: '/a', element: <Capture /> },
        { path: '/b', element: <h1>page b</h1> },
      ],
    }], { initialEntries: ['/a'] })
    render(<I18nProvider initial="zh-TW"><ToastProvider><RouterProvider router={router} /></ToastProvider></I18nProvider>)
    act(() => { toast.error('儲存失敗') })
    await userEvent.click(screen.getByRole('link', { name: 'next' }))
    expect(screen.getByRole('heading', { name: 'page b' })).toBeInTheDocument()
    expect(shown()).toEqual(['儲存失敗'])
  })

  it('removes success after four seconds, waits while hovered, and keeps an error', () => {
    vi.useFakeTimers({ toFake: ['setTimeout', 'clearTimeout', 'performance'] })
    open()
    act(() => { toast.success('已儲存') })
    act(() => vi.advanceTimersByTime(3000))
    fireEvent.mouseOver(cards()[0]!)
    act(() => vi.advanceTimersByTime(60_000))
    expect(shown()).toEqual(['已儲存'])
    fireEvent.mouseOut(cards()[0]!)
    act(() => vi.advanceTimersByTime(1000))
    expect(shown()).toEqual([])
    act(() => { toast.error('失敗') })
    act(() => vi.advanceTimersByTime(60_000))
    expect(shown()).toEqual(['失敗'])
  })

  it('announces results politely and errors assertively, with no empty role left behind', () => {
    open()
    expect(screen.queryByRole('status')).toBeNull()
    expect(screen.queryByRole('alert')).toBeNull()
    act(() => { toast.success('已儲存') })
    expect(screen.getByRole('status')).toHaveTextContent('已儲存')
    act(() => { toast.error('失敗') })
    expect(screen.getByRole('alert')).toHaveTextContent('失敗')
    expect(screen.queryByRole('status')).toBeNull()
  })

  it('shows one at a time: the newest replaces the last, including an earlier error', () => {
    open()
    act(() => { toast.error('封存失敗') })
    act(() => { toast.error('又失敗') })
    expect(shown()).toEqual(['又失敗'])
    act(() => { toast.success('已封存') })
    expect(shown()).toEqual(['已封存'])
  })

  it('updates a notice with the same id in place and withdraws it by id', () => {
    open()
    act(() => { toast.error('無法連線', { id: 'sign-out' }) })
    const [card] = cards()
    act(() => { toast.error('系統忙碌', { id: 'sign-out' }) })
    expect(cards()).toEqual([card])
    expect(shown()).toEqual(['系統忙碌'])
    act(() => { toast.dismiss('other') })
    expect(shown()).toEqual(['系統忙碌'])
    act(() => { toast.dismiss('sign-out') })
    expect(shown()).toEqual([])
  })

  it('runs the action and closes with the keyboard', async () => {
    open()
    const retry = vi.fn()
    act(() => { toast.error('失敗', { action: { label: '重試', onClick: retry } }) })
    await userEvent.tab()
    expect(screen.getByRole('button', { name: '重試' })).toHaveFocus()
    await userEvent.keyboard('{Enter}')
    expect(retry).toHaveBeenCalledOnce()
    expect(shown()).toEqual(['失敗'])
    await userEvent.tab()
    expect(screen.getByRole('button', { name: '關閉通知' })).toHaveFocus()
    await userEvent.keyboard('{Enter}')
    expect(shown()).toEqual([])
  })

  it('makes background notices wait and brings back the ones that were interrupted', () => {
    vi.useFakeTimers({ toFake: ['setTimeout', 'clearTimeout', 'performance'] })
    open()
    act(() => { toast.error('儲存失敗') })
    act(() => {
      toast.error('總結失敗', { id: 'job-1', background: true })
      toast.success('邏輯樹已完成', { id: 'job-2', background: true })
    })
    expect(shown()).toEqual(['儲存失敗'])
    fireEvent.click(screen.getByRole('button', { name: '關閉通知' }))
    expect(shown()).toEqual(['總結失敗'])
    act(() => { toast.success('已封存') })
    expect(shown()).toEqual(['已封存'])
    act(() => vi.advanceTimersByTime(4000))
    expect(shown()).toEqual(['總結失敗'])
    act(() => { toast.dismiss('job-2') })
    fireEvent.click(screen.getByRole('button', { name: '關閉通知' }))
    expect(shown()).toEqual([])
  })

  it('forgets everything when the account changes and ignores late results of the previous one', () => {
    const { switchAccount } = open(null, 'a')
    act(() => {
      toast.error('A 的錯誤')
      toast.error('A 的總結失敗', { background: true })
    })
    const previous = toast
    switchAccount(undefined)
    expect(shown()).toEqual([])
    switchAccount('b')
    act(() => { previous.success('A 的晚到結果') })
    expect(shown()).toEqual([])
    act(() => { toast.success('B 已儲存') })
    expect(shown()).toEqual(['B 已儲存'])
  })
})

describe('a toast derived from page state', () => {
  function Page({ notice }: { notice: Parameters<typeof useToastFor>[0] }) {
    useToastFor(notice)
    return null
  }
  const tree = (page: React.ReactNode) => <I18nProvider initial="zh-TW"><ToastProvider>{page}</ToastProvider></I18nProvider>

  it('follows the state, and stays when the page is left', () => {
    reduceMotion()
    const { rerender } = render(tree(<Page notice={null} />))
    expect(shown()).toEqual([])
    rerender(tree(<Page notice={{ id: 1, kind: 'error', message: '失敗' }} />))
    expect(shown()).toEqual(['失敗'])
    rerender(tree(<Page notice={null} />))
    expect(shown()).toEqual([])
    rerender(tree(<Page notice={{ id: 2, kind: 'success', message: '成功' }} />))
    rerender(tree(null))
    expect(shown()).toEqual(['成功'])
  })

  it('is withdrawn with the page when its action needs the page', () => {
    reduceMotion()
    const { rerender } = render(tree(<Page notice={{ id: 1, kind: 'info', message: '已清除', action: { label: '復原', onClick: () => {} } }} />))
    expect(shown()).toEqual(['已清除'])
    rerender(tree(null))
    expect(shown()).toEqual([])
  })
})

describe('where the shared toast is shown', () => {
  function Dialogs() {
    const [confirm, setConfirm] = useState(false)
    return (
      <>
        <button type="button" onClick={() => setConfirm(true)}>open</button>
        <ConfirmDialog open={confirm} onOpenChange={setConfirm} title="刪除？" description="" confirmLabel="刪除" onConfirm={() => setConfirm(false)} />
      </>
    )
  }

  it('moves into an open dialog, where it can be used, and back out when that closes', async () => {
    open(<Dialogs />)
    act(() => { toast.error('封存失敗') })
    expect(host().parentElement).toBe(document.body)
    await userEvent.click(screen.getByRole('button', { name: 'open' }))
    const dialog = screen.getByRole('alertdialog')
    await waitFor(() => expect(dialog).toContainElement(host()))
    // 報讀區留在原處，視窗開著也不會被隱藏
    expect(screen.getByRole('alert')).toHaveTextContent('封存失敗')

    await userEvent.click(within(dialog).getByRole('button', { name: '關閉通知' }))
    expect(shown()).toEqual([])
    expect(dialog).toBeInTheDocument()

    act(() => { toast.success('總結已完成') })
    await userEvent.click(within(dialog).getByRole('button', { name: '刪除' }))
    await waitFor(() => expect(host().parentElement).toBe(document.body))
    expect(shown()).toEqual(['總結已完成'])
  })

  it('sits with the local toast above the fixed actions of a BookDialog', async () => {
    open(
      <BookDialog title="編輯題目" close={() => {}}>
        <BookDialogActions toast={{ notification: { id: 1, kind: 'error', message: '儲存失敗' }, dismissLabel: '關閉', onDismiss: () => {} }}>
          <button type="button">儲存</button>
        </BookDialogActions>
      </BookDialog>,
    )
    act(() => { toast.success('總結已完成', { background: true }) })
    const slot = document.querySelector('.vedute-toast-slot')!
    await waitFor(() => expect(slot).toContainElement(host()))
    expect(within(slot as HTMLElement).getByText('儲存失敗', { selector: 'p' })).toBeInTheDocument()
    expect(within(slot as HTMLElement).getByText('總結已完成', { selector: 'p' })).toBeInTheDocument()
  })

  it('uses the slot above the message box while it is on screen', async () => {
    let scrolled = (_: { isIntersecting: boolean }[]) => {}
    vi.stubGlobal('IntersectionObserver', class {
      constructor(callback: typeof scrolled) { scrolled = callback }
      observe() {}
      disconnect() {}
    })
    function Composer() {
      const [active, setActive] = useState(true)
      return active
        ? <div className="relative"><ToastSlot /><button type="button" onClick={() => setActive(false)}>end</button></div>
        : null
    }
    open(<Composer />)
    act(() => { toast.error('總結失敗') })
    expect(document.querySelector('.vedute-toast-slot')).toContainElement(host())
    act(() => scrolled([{ isIntersecting: false }]))
    expect(host().parentElement).toBe(document.body)
    act(() => scrolled([{ isIntersecting: true }]))
    expect(document.querySelector('.vedute-toast-slot')).toContainElement(host())
    await userEvent.click(screen.getByRole('button', { name: 'end' }))
    expect(host().parentElement).toBe(document.body)
    expect(shown()).toEqual(['總結失敗'])
  })
})
