import { render, screen, waitFor, within } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { useState } from 'react'
import { expect, it, vi } from 'vitest'
import { I18nProvider } from '@/i18n'
import { ConfirmDialog } from './confirm-dialog'

function Example({ onConfirm, pending = false }: { onConfirm: () => void; pending?: boolean }) {
  const [open, setOpen] = useState(false)
  return (
    <>
      <button onClick={() => setOpen(true)}>開啟確認</button>
      <ConfirmDialog open={open} onOpenChange={setOpen} title="刪除項目？"
        description="刪除後無法復原。" confirmLabel="刪除" onConfirm={onConfirm}
        pending={pending} destructive />
    </>
  )
}

it('focuses cancel and restores the opening button after Escape', async () => {
  const onConfirm = vi.fn()
  const user = userEvent.setup()
  render(<I18nProvider initial="zh-TW"><Example onConfirm={onConfirm} /></I18nProvider>)
  const trigger = screen.getByRole('button', { name: '開啟確認' })
  await user.click(trigger)
  const dialog = await screen.findByRole('alertdialog', { name: '刪除項目？' })
  expect(dialog).toHaveAccessibleDescription('刪除後無法復原。')
  expect(within(dialog).getByRole('button', { name: '取消' })).toHaveFocus()

  await user.keyboard('{Escape}')
  expect(screen.queryByRole('alertdialog')).not.toBeInTheDocument()
  await waitFor(() => expect(trigger).toHaveFocus())
  expect(onConfirm).not.toHaveBeenCalled()
})

it('accepts keyboard confirmation and keeps a pending dialog open', async () => {
  const onConfirm = vi.fn()
  const user = userEvent.setup()
  function PendingExample() {
    const [pending, setPending] = useState(false)
    return <Example pending={pending} onConfirm={() => { onConfirm(); setPending(true) }} />
  }
  render(<I18nProvider initial="zh-TW"><PendingExample /></I18nProvider>)
  await user.click(screen.getByRole('button', { name: '開啟確認' }))
  const dialog = await screen.findByRole('alertdialog')
  const confirm = within(dialog).getByRole('button', { name: '刪除' })
  await user.tab()
  expect(confirm).toHaveFocus()
  await user.keyboard('{Enter}')
  expect(confirm).toBeDisabled()
  expect(within(dialog).getByRole('button', { name: '取消' })).toBeDisabled()
  await user.keyboard('{Escape}')
  expect(dialog).toBeInTheDocument()
  expect(onConfirm).toHaveBeenCalledTimes(1)
})

it('shows only the confirm button when it just acknowledges', async () => {
  const onConfirm = vi.fn()
  render(<I18nProvider initial="zh-TW">
    <ConfirmDialog open onOpenChange={() => {}} title="點數不足" description="還差 20 點。"
      confirmLabel="知道了" onConfirm={onConfirm} acknowledgeOnly />
  </I18nProvider>)
  const dialog = await screen.findByRole('alertdialog', { name: '點數不足' })
  expect(within(dialog).queryByRole('button', { name: '取消' })).not.toBeInTheDocument()
  await waitFor(() => expect(within(dialog).getByRole('button', { name: '知道了' })).toHaveFocus())
  await userEvent.click(within(dialog).getByRole('button', { name: '知道了' }))
  expect(onConfirm).toHaveBeenCalledOnce()
})
