import { render, screen } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { expect, it } from 'vitest'
import { InfoHint } from './info-hint'

it('keeps the detail behind an icon until hover, focus or tap', async () => {
  const user = userEvent.setup()
  render(<InfoHint kind="warn" label="注意">翻譯尚待完成</InfoHint>)
  const trigger = screen.getByRole('button', { name: '注意' })
  expect(trigger).toHaveAttribute('data-vedute-info-hint', 'warn')
  expect(screen.queryByRole('tooltip')).toBeNull()

  await user.click(trigger)
  expect(await screen.findByRole('tooltip')).toHaveTextContent('翻譯尚待完成')
  await user.keyboard('{Escape}')
  expect(screen.queryByRole('tooltip')).toBeNull()
})

it('uses a separate icon for plain information', () => {
  render(<InfoHint label="說明">細節</InfoHint>)
  expect(screen.getByRole('button', { name: '說明' })).toHaveAttribute('data-vedute-info-hint', 'info')
})

it('uses sparkles in the AI colour for what AI produced', () => {
  render(<InfoHint kind="ai" label="總結說明">總結由 AI 產生</InfoHint>)
  const trigger = screen.getByRole('button', { name: '總結說明' })
  expect(trigger).toHaveAttribute('data-vedute-info-hint', 'ai')
  expect(trigger).toHaveClass('text-caeruleum')
  expect(trigger.querySelector('.lucide-sparkles')).toBeInTheDocument()
})

it('uses a lock for who can see the content', () => {
  render(<InfoHint kind="privacy" label="隱私說明">教師看得到</InfoHint>)
  expect(screen.getByRole('button', { name: '隱私說明' })).toHaveAttribute('data-vedute-info-hint', 'privacy')
})
