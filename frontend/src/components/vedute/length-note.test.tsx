import { fireEvent, render, screen } from '@testing-library/react'
import { useState } from 'react'
import { expect, test } from 'vitest'
import { I18nProvider } from '@/i18n'
import { Field } from './field'

function Example({ saved = '' }: { saved?: string }) {
  const [value, setValue] = useState(saved)
  return (
    <I18nProvider initial="zh-TW">
      <Field label="標題" limit={10} savedValue={saved} value={value} onChange={(e) => setValue(e.target.value)} />
    </I18nProvider>
  )
}

test('接近上限才顯示字數，超過時保留內容並說明', () => {
  render(<Example />)
  const input = screen.getByRole('textbox', { name: '標題' })

  fireEvent.change(input, { target: { value: '一二三' } })
  expect(screen.queryByText(/／10/)).not.toBeInTheDocument()

  fireEvent.change(input, { target: { value: '😀'.repeat(8) } })
  expect(screen.getByText('8／10')).toBeInTheDocument()
  expect(input).not.toHaveAttribute('aria-invalid', 'true')

  fireEvent.change(input, { target: { value: '字'.repeat(12) } })
  expect(input).toHaveValue('字'.repeat(12))
  expect(input).toHaveAttribute('aria-invalid', 'true')
  expect(input).toHaveAccessibleDescription('目前 12 字，最多 10 字，請縮短後再送出。')
})

test('沒改動的舊內容不標成錯誤', () => {
  render(<Example saved={'舊'.repeat(12)} />)
  const input = screen.getByRole('textbox', { name: '標題' })
  expect(input).not.toHaveAttribute('aria-invalid', 'true')
  fireEvent.change(input, { target: { value: '改'.repeat(12) } })
  expect(input).toHaveAttribute('aria-invalid', 'true')
})
