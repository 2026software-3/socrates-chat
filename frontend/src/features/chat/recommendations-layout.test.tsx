import { screen, within } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { http, HttpResponse } from 'msw'
import { describe, expect, it } from 'vitest'
import { RecommendationsPanel } from '@/features/chat/recommendations-panel'
import { recommendationReady } from '@/test/recommendations-data'
import { apiError, makeMe, mockMe, renderApp } from '@/test/render'
import { server } from '@/test/server'

describe('Vedute recommendation list', () => {
  it.each([
    ['zh-TW', '推薦書單', '推薦書單說明', '推薦是理解不同觀點的起點，不是這道難題的標準答案。'],
    ['en', 'Recommended reading', 'About Recommended reading', 'These recommendations are a starting point for understanding different perspectives, not the definitive answer to this question.'],
    ['es', 'Lecturas recomendadas', 'Información sobre Lecturas recomendadas', 'Estas recomendaciones son un punto de partida para comprender distintas perspectivas, no la respuesta definitiva a esta pregunta.'],
  ] as const)('groups works as cards and explains their purpose in %s', async (lang, title, hint, note) => {
    const [book] = recommendationReady.recommendations
    const [edition] = book!.editions
    const second = {
      ...book!,
      editions: [{ ...edition!, title: '合成書目：沒有封面的版本', authors: null, isbn: null, external_sources: [] }],
    }
    mockMe(makeMe({ student: true }, { language: lang }))
    server.use(http.get('/api/conversations/c1/recommendations', () => HttpResponse.json({
      ...recommendationReady,
      recommendations: [book, second],
    })))
    renderApp(<RecommendationsPanel conversationId="c1" />, { lang })

    const panel = within(await screen.findByRole('region', { name: title }))
    await panel.findByRole('heading', { name: edition!.title })
    const list = within(panel.getByRole('list', { name: title }))
    const [firstCard, secondCard] = list.getAllByRole('listitem')
    expect(list.getAllByRole('listitem')).toHaveLength(2)
    expect(within(firstCard!).getByText('SOCRATES')).toBeVisible()
    expect(within(firstCard!).getByText(book!.reason)).toBeVisible()
    expect(within(firstCard!).getByText(book!.question)).toBeVisible()
    expect(within(secondCard!).getByRole('heading', { name: second.editions[0]!.title })).toBeVisible()
    expect(panel.queryByText(note)).toBeNull()
    await userEvent.click(panel.getByRole('button', { name: hint }))
    expect(await screen.findByRole('tooltip')).toHaveTextContent(note)
  })
})

describe('Vedute recommendation fallback', () => {
  it('uses book-card skeletons with a single loading announcement', async () => {
    mockMe(makeMe({ student: true }))
    server.use(http.get('/api/conversations/c1/recommendations', () => HttpResponse.json({
      ...recommendationReady, status: 'pending', recommendations: [],
    })))
    renderApp(<RecommendationsPanel conversationId="c1" />)

    const panel = await screen.findByRole('region', { name: '推薦書單' })
    expect(within(panel).getByRole('status')).toHaveTextContent('正在產生推薦書單…')
    expect(within(panel).queryByRole('progressbar')).not.toBeInTheDocument()
    expect(panel.querySelectorAll('[aria-busy="true"] .vedute-skeleton[aria-hidden="true"]')).toHaveLength(8)
  })

  it('explains that the summary and conversation remain readable when no books match', async () => {
    mockMe(makeMe({ student: true }))
    server.use(http.get('/api/conversations/c1/recommendations', () => HttpResponse.json({
      ...recommendationReady, status: 'no_results', recommendations: [],
    })))
    renderApp(<RecommendationsPanel conversationId="c1" />)

    const panel = within(await screen.findByRole('region', { name: '推薦書單' }))
    expect(await panel.findByText('目前找不到可靠的資料')).toBeVisible()
    expect(panel.getByText('仍可閱讀摘要與對話紀錄。')).toBeVisible()
    expect(panel.queryByRole('button')).not.toBeInTheDocument()
  })

  it('keeps a retryable failure distinct from a read error', async () => {
    mockMe(makeMe({ student: true }))
    server.use(http.get('/api/conversations/c1/recommendations', () => HttpResponse.json({
      ...recommendationReady, status: 'failed', can_retry: true, recommendations: [],
    })))
    renderApp(<RecommendationsPanel conversationId="c1" />)

    const alert = within(await screen.findByRole('alert'))
    expect(alert.getByRole('button', { name: '重試推薦' })).toBeEnabled()
    expect(alert.queryByRole('button', { name: '重新讀取推薦' })).not.toBeInTheDocument()
  })

  it('offers a primary reload action in the read error alert', async () => {
    mockMe(makeMe({ student: true }))
    server.use(http.get('/api/conversations/c1/recommendations', () => apiError(500, 'internal')))
    renderApp(<RecommendationsPanel conversationId="c1" />)

    const alert = within(await screen.findByRole('alert'))
    expect(alert.getByText('推薦載入失敗')).toBeVisible()
    expect(alert.getByRole('button', { name: '重新讀取推薦' })).toHaveAttribute('data-vedute-variant', 'primary')
  })
})
