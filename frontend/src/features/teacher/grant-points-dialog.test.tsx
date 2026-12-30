import { screen, waitFor, within } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { http, HttpResponse } from 'msw'
import { describe, expect, it } from 'vitest'
import { GrantPointsDialog } from './grant-points-dialog'
import { renderTeacherPage, student } from './test-helpers'
import { apiError } from '@/test/render'
import { server } from '@/test/server'

const target = student(null, { display_name: '合成學生' })
const endpoint = `/api/admin/students/${target.id}/points`

describe('admin point grants', () => {
  it('reviews the student and points, retries with the same request ID after a lost response', async () => {
    const requests: unknown[] = []
    server.use(http.post(endpoint, async ({ request }) => {
      requests.push(await request.json())
      return requests.length === 1 ? apiError(500, 'internal') : new HttpResponse(null, { status: 204 })
    }))
    let closed = false
    renderTeacherPage(<GrantPointsDialog student={target} onClose={() => { closed = true }} />, undefined, { admin: true })
    const dialog = await screen.findByRole('alertdialog')
    await userEvent.type(within(dialog).getByLabelText('發放點數'), '50')
    await userEvent.type(within(dialog).getByLabelText('發放原因'), '合成測試獎勵')
    await userEvent.click(within(dialog).getByRole('button', { name: '下一步' }))
    expect(requests).toHaveLength(0)
    expect(within(dialog).getByText(/12345678A/)).toBeInTheDocument()
    await userEvent.click(within(dialog).getByRole('button', { name: '確認發放' }))
    expect(await within(dialog).findByRole('alert')).toBeInTheDocument()
    await userEvent.click(within(dialog).getByRole('button', { name: '確認發放' }))
    await waitFor(() => expect(closed).toBe(true))
    expect(requests).toHaveLength(2)
    expect(requests[0]).toEqual(requests[1])
    expect(requests[0]).toMatchObject({ points: 50, reason: '合成測試獎勵' })
    expect((requests[0] as { request_id: string }).request_id).toMatch(/^[0-9a-f-]{36}$/)
  })

  it('rejects nonpositive, fractional and overflowing points and blank reasons locally', async () => {
    let calls = 0
    server.use(http.post(endpoint, () => { calls++; return new HttpResponse(null, { status: 204 }) }))
    renderTeacherPage(<GrantPointsDialog student={target} onClose={() => {}} />, undefined, { admin: true })
    const amount = await screen.findByRole('textbox', { name: '發放點數' })
    for (const value of ['0', '-1', '1.5', '2147483648']) {
      await userEvent.clear(amount)
      await userEvent.type(amount, value)
      await userEvent.click(screen.getByRole('button', { name: '下一步' }))
      expect(screen.getByRole('alert')).toBeInTheDocument()
    }
    await userEvent.clear(amount)
    await userEvent.type(amount, '10')
    await userEvent.click(screen.getByRole('button', { name: '下一步' }))
    expect(screen.getByRole('alert')).toBeInTheDocument()
    expect(calls).toBe(0)
  })
})
