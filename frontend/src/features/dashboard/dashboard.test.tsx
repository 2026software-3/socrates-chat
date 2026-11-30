import { screen, within } from '@testing-library/react'
import { http, HttpResponse } from 'msw'
import { describe, expect, it } from 'vitest'
import { PersonalDashboardContent } from '@/features/dashboard/personal-dashboard-page'
import { renderTeacherPage } from '@/features/teacher/test-helpers'
import type { PersonalDashboard } from '@/lib/types'
import { server } from '@/test/server'

const personal: PersonalDashboard = {
  total_conversations: 4,
  total_turns: 17,
  completed: 3,
  recent: [
    { conversation_id: 'c1', title: '電車難題', ended_at: '2026-10-02T10:00:00Z', stage: 3, turn_count: 6, stance: '傾向拉桿', claim: '該拉桿', title_pending: false },
    { conversation_id: 'c2', title: '說謊可以嗎', ended_at: '2026-10-01T10:00:00Z', stage: 2, turn_count: 5, stance: '不可以', claim: null, title_pending: false },
  ],
}

describe('personal dashboard content (shown on the student profile stats tab)', () => {
  it('shows my own counts and recent discussions with 查看總結 links', async () => {
    server.use(http.get('/api/dashboard/me', () => HttpResponse.json(personal)))
    renderTeacherPage(<PersonalDashboardContent />, undefined, { student: true })
    expect(await screen.findByText('已完成的討論')).toBeInTheDocument()
    expect(screen.getByText('3')).toBeInTheDocument()
    expect(screen.getByText('進行中的討論')).toBeInTheDocument()
    expect(screen.getByText('1')).toBeInTheDocument()
    expect(screen.getByText('對話總數')).toBeInTheDocument()
    expect(screen.getByText('4')).toBeInTheDocument()

    const row = screen.getByText('電車難題').closest('li') as HTMLElement
    expect(within(row).getByRole('link', { name: /查看總結/ })).toHaveAttribute('href', '/conversations/c1')
    expect(screen.getByText('說謊可以嗎')).toBeInTheDocument()
    expect(screen.getByText('統計只有你自己看得到')).toBeInTheDocument()
  })

  it('shows no radar chart and no ethical school label', async () => {
    server.use(http.get('/api/dashboard/me', () => HttpResponse.json(personal)))
    renderTeacherPage(<PersonalDashboardContent />, undefined, { student: true })
    await screen.findByText('電車難題')
    expect(screen.queryByTestId('radar-chart')).not.toBeInTheDocument()
    expect(screen.queryByText(/效益主義|義務論|德行倫理|契約論|關懷倫理|存在主義|論證傾向|學派/)).not.toBeInTheDocument()
  })

  it('invites the student to start when nothing is finished yet', async () => {
    server.use(
      http.get('/api/dashboard/me', () => HttpResponse.json({ ...personal, total_conversations: 1, completed: 0, recent: [] })),
    )
    renderTeacherPage(<PersonalDashboardContent />, undefined, { student: true })
    expect(await screen.findByText(/完成第一場討論後/u)).toBeInTheDocument()
    expect(screen.getByRole('link', { name: '選擇題目開始討論' })).toHaveAttribute('href', '/')
  })
})