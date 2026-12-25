import { screen, within } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { http, HttpResponse } from 'msw'
import { describe, expect, it } from 'vitest'
import { SummaryPanel } from '@/features/chat/summary-panel'
import { makeSummary } from '@/features/chat/test-data'
import type { Lang } from '@/i18n/define'
import type { SummaryView } from '@/lib/types'
import { apiError, makeMe, mockMe, renderApp } from '@/test/render'
import { server } from '@/test/server'

function mockSummaryEndpoint(...list: SummaryView[]) {
  let i = 0
  server.use(
    http.get('/api/conversations/c1/summary', () => {
      return HttpResponse.json(list[Math.min(i++, list.length - 1)])
    }),
  )
}

function renderPanel(
  props: Partial<Parameters<typeof SummaryPanel>[0]> = {},
  lang: Lang = 'zh-TW',
) {
  mockMe(makeMe({ student: true }, { language: lang }))
  return renderApp(
    <SummaryPanel
      conversationId="c1"
      topicTitle="合成題目：電車難題"
      turnCount={4}
      classroomName="合成 A 班"
      pollMs={5}
      maxPollMs={80}
      {...props}
    />,
  )
}

describe('SummaryPanel: Vedute layout and states', () => {
  it.each([
    ['2026-03-05T09:00:00Z', /結束$/, /^完成於/],
    [null, /^完成於/, /結束$/],
  ])('shows only one date when ended_at is %s', async (endedAt, shown, hidden) => {
    mockSummaryEndpoint(makeSummary({ completed_at: '2026-03-05T09:01:00Z' }))
    renderPanel({ endedAt })

    const region = await screen.findByRole('region', { name: 'AI 學習總結' })
    expect(await within(region).findByText((text) => /\d/.test(text) && shown.test(text))).toBeInTheDocument()
    expect(within(region).queryByText((text) => /\d/.test(text) && hidden.test(text))).not.toBeInTheDocument()
  })

  it('renders Vedute engraving header, claim block, icon rows, Caeruleum AI note, and primary back link', async () => {
    mockSummaryEndpoint(
      makeSummary({
        claim: '合成主張：在無法避免傷害時應採最小損害原則',
        stance: '合成立場：支持扳動拉桿',
        reasons: '1. 拯救五人生命大於一人\n2. 行為與不作為皆需承擔道德責任',
      }),
    )
    renderPanel()

    const region = await screen.findByRole('region', { name: 'AI 學習總結' })
    await within(region).findByText('你的最終主張')
    // 返回動作由 ConversationView 的操作區提供。
    expect(within(region).queryByRole('link', { name: '回到我的對話' })).not.toBeInTheDocument()

    expect(within(region).queryByText('ΠΙΝ.')).not.toBeInTheDocument()
    expect(within(region).getByText('合成題目：電車難題')).toBeInTheDocument()
    expect(within(region).getByText('合成 A 班')).toBeInTheDocument()
    expect(within(region).getByText('回合：4')).toBeInTheDocument()

    // 最終主張區塊（紙色底＋墨色左線）
    const claimText = within(region).getByText('合成主張：在無法避免傷害時應採最小損害原則')
    expect(claimText.closest('[data-vedute-claim]')).not.toBeNull()

    // 立場與核心理由皆具備 36x36 圖示方塊
    expect(region.querySelectorAll('[data-vedute-icon-box]')).toHaveLength(2)
    expect(within(region).getByText('合成立場：支持扳動拉桿')).toBeInTheDocument()
    expect(within(region).getByText(/1\. 拯救五人生命大於一人/)).toBeInTheDocument()

    // 龐貝藍 AI 說明列
    const noteRow = within(region).getByText('這份總結由 AI 產生，你無法編輯。').closest('[data-vedute-ai-note]')
    expect(noteRow).not.toBeNull()
    expect(within(region).getByText('它整理立場脈絡，不是成績或正誤評判。')).toBeInTheDocument()
  })

  it('uses Vedute SkeletonRegion and Skeleton blocks while summary is pending (no spinner)', async () => {
    mockSummaryEndpoint(makeSummary({ status: 'pending', claim: null, stance: null, reasons: null, completed_at: null }))
    renderPanel({ maxPollMs: 5000 })

    const region = await screen.findByRole('region', { name: 'AI 學習總結' })
    expect(await within(region).findByText('正在產生總結…')).toBeInTheDocument()
    expect(region.querySelector('[aria-busy="true"]')).not.toBeNull()
    expect(region.querySelectorAll('.vedute-skeleton').length).toBeGreaterThanOrEqual(3)
    expect(region.querySelector('.animate-spin')).toBeNull()
  })

  it('renders Vedute error Alert with quiet retry button when summary generation fails', async () => {
    mockSummaryEndpoint(
      makeSummary({ status: 'failed', claim: null, stance: null, reasons: null, completed_at: null }),
      makeSummary(),
    )
    server.use(
      http.post('/api/conversations/c1/summary/retry', () =>
        HttpResponse.json(makeSummary({ status: 'pending', stance: null, reasons: null, completed_at: null }), { status: 202 }),
      ),
    )
    renderPanel()

    const alert = await screen.findByRole('alert')
    expect(alert).toHaveClass('vedute-alert')
    expect(alert).toHaveAttribute('data-kind', 'error')

    const retryBtn = within(alert).getByRole('button', { name: '重新產生總結' })
    expect(retryBtn).toHaveAttribute('data-vedute-variant', 'quiet')
    await userEvent.click(retryBtn)
    expect(await screen.findByText('合成立場：支持扳動拉桿')).toBeInTheDocument()
  })

  it('renders Vedute error Alert when summary API returns HTTP 500', async () => {
    server.use(http.get('/api/conversations/c1/summary', () => apiError(500, 'internal')))
    renderPanel()

    const alert = await screen.findByRole('alert')
    expect(alert).toHaveClass('vedute-alert')
    expect(alert).toHaveAttribute('data-kind', 'error')
    expect(within(alert).getByText('系統發生錯誤，請稍後再試。')).toBeInTheDocument()
    expect(within(alert).getByRole('button', { name: '重試' })).toHaveAttribute('data-vedute-variant', 'quiet')
  })

  it('renders Vedute info Alert when polling exceeds maxPollMs', async () => {
    mockSummaryEndpoint(makeSummary({ status: 'pending', claim: null, stance: null, reasons: null, completed_at: null }))
    renderPanel({ pollMs: 5, maxPollMs: 25 })

    const slowText = await screen.findByText('總結花的時間比預期久。')
    const alert = slowText.closest('[role="status"]')
    expect(alert).not.toBeNull()
    expect(alert).toHaveClass('vedute-alert')
    expect(alert).toHaveAttribute('data-kind', 'info')
    expect(within(alert as HTMLElement).getByRole('button', { name: '再檢查一次' })).toHaveAttribute('data-vedute-variant', 'quiet')
  })

  it('handles empty/null claim, stance, and reasons gracefully without empty boxes', async () => {
    mockSummaryEndpoint(makeSummary({ claim: null, stance: null, reasons: null }))
    renderPanel()

    const region = await screen.findByRole('region', { name: 'AI 學習總結' })
    await within(region).findByText('這份總結由 AI 產生，你無法編輯。')
    expect(region.querySelector('[data-vedute-claim]')).toBeNull()
    expect(region.querySelectorAll('[data-vedute-icon-box]')).toHaveLength(0)
    expect(within(region).getByText('目前沒有摘要內容。')).toBeVisible()
    expect(within(region).getByText('這份總結由 AI 產生，你無法編輯。')).toBeInTheDocument()
  })

  it('keeps partial content and omits blank fields without reporting an empty summary', async () => {
    mockSummaryEndpoint(makeSummary({ claim: '  ', stance: null, reasons: '仍有理由' }))
    renderPanel()
    const region = await screen.findByRole('region', { name: 'AI 學習總結' })
    expect(await within(region).findByText('仍有理由')).toBeVisible()
    expect(region.querySelector('[data-vedute-claim]')).toBeNull()
    expect(region.querySelectorAll('[data-vedute-icon-box]')).toHaveLength(1)
    expect(within(region).queryByText('目前沒有摘要內容。')).toBeNull()
  })

  it('renders translated labels in English and Spanish (S-12.1)', async () => {
    mockSummaryEndpoint(makeSummary({ claim: 'Final synthetic claim' }))
    const enView = renderPanel({}, 'en')
    expect(await screen.findByRole('region', { name: 'AI learning summary' })).toBeInTheDocument()
    expect(await screen.findByText('It organizes your reasoning without grading or judging right or wrong.')).toBeInTheDocument()
    expect(screen.getByText('Your final claim')).toBeInTheDocument()
    enView.unmount()

    renderPanel({}, 'es')
    expect(await screen.findByRole('region', { name: 'Resumen de aprendizaje de la IA' })).toBeInTheDocument()
    expect(await screen.findByText('Organiza tu postura y argumentos; no es una calificación ni un juicio de acierto o error.')).toBeInTheDocument()
    expect(screen.getByText('Tu afirmación final')).toBeInTheDocument()
  })
})
