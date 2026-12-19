import { screen, within } from '@testing-library/react'
import { http, HttpResponse } from 'msw'
import { describe, expect, it } from 'vitest'
import { PersonalDashboardContent } from '@/features/dashboard/personal-dashboard-page'
import { renderTeacherPage } from '@/features/teacher/test-helpers'
import type { PersonalDashboard } from '@/lib/types'
import { server } from '@/test/server'

const personal: PersonalDashboard = {
  total_conversations: 6,
  total_turns: 17,
  completed: 3,
  in_progress: 1,
  conversations_30d: 5,
  conversations_7d: 2,
  points_earned: 120,
  recent: [
    { conversation_id: 'c1', title: '電車難題', ended_at: '2026-10-02T10:00:00Z', stage: 3, turn_count: 6, stance: '傾向拉桿', claim: '該拉桿', title_pending: false },
    { conversation_id: 'c2', title: '說謊可以嗎', ended_at: '2026-10-01T10:00:00Z', stage: 2, turn_count: 5, stance: '不可以', claim: null, title_pending: false },
  ],
}

describe('personal dashboard content (shown on the student profile stats tab)', () => {
  it('shows my own counts, time-window bars, points earned, and recent discussions', async () => {
    server.use(
      http.get('/api/dashboard/me', () => HttpResponse.json(personal)),
      http.get('/api/points', () => HttpResponse.json({ balance: 85 })),
    )
    renderTeacherPage(<PersonalDashboardContent />, undefined, { student: true })
    expect(await screen.findByText('已完成的討論')).toBeInTheDocument()
    expect(screen.getByText('3')).toBeInTheDocument()
    expect(screen.getByText('進行中的討論')).toBeInTheDocument()
    // 總數 6 - 已完成 3 = 3，但後端 in_progress 為 1（已排除總結失敗），畫面應顯示 1
    expect(screen.getByText('1')).toBeInTheDocument()
    expect(screen.getByText('對話總數')).toBeInTheDocument()
    expect(screen.getByText('6')).toBeInTheDocument()

    // 對話次數三列（全部 / 近 30 天 / 近 7 天）
    const countSection = screen.getByRole('region', { name: '對話次數' })
    expect(within(countSection).getByText('全部')).toBeInTheDocument()
    expect(within(countSection).getByText('6 場')).toBeInTheDocument()
    expect(within(countSection).getByText('近 30 天')).toBeInTheDocument()
    expect(within(countSection).getByText('5 場')).toBeInTheDocument()
    expect(within(countSection).getByText('近 7 天')).toBeInTheDocument()
    expect(within(countSection).getByText('2 場')).toBeInTheDocument()

    // 點數與成就（目前點數 85、累積獲得點數 120）
    const pointsSection = screen.getByRole('region', { name: '點數與成就' })
    expect(within(pointsSection).getByText('目前點數')).toBeInTheDocument()
    expect(within(pointsSection).getByText('85')).toBeInTheDocument()
    expect(within(pointsSection).getByText('累積獲得點數')).toBeInTheDocument()
    expect(within(pointsSection).getByText('120')).toBeInTheDocument()

    const row = screen.getByText('電車難題').closest('li') as HTMLElement
    expect(within(row).getByRole('link', { name: /查看總結/ })).toHaveAttribute('href', '/conversations/c1')
    expect(screen.getByText('說謊可以嗎')).toBeInTheDocument()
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
      http.get('/api/dashboard/me', () =>
        HttpResponse.json({
          ...personal,
          total_conversations: 1,
          completed: 0,
          in_progress: 1,
          conversations_30d: 1,
          conversations_7d: 1,
          recent: [],
        }),
      ),
    )
    renderTeacherPage(<PersonalDashboardContent />, undefined, { student: true })
    expect(await screen.findByText(/完成第一場討論後/u)).toBeInTheDocument()
    expect(screen.getByRole('link', { name: '選擇題目開始討論' })).toHaveAttribute('href', '/')
  })
})