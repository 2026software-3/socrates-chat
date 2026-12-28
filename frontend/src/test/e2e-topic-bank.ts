import { http, HttpResponse } from 'msw'
import type { SetupWorker } from 'msw/browser'
import type { Topic } from '@/lib/types'

import { RELEASE_TOPIC_BANK_READ, TOPIC_BANK_RETRY_READY, TOPIC_TITLES } from './e2e-topic-bank-data'

export function mockTopicBank(worker: SetupWorker, scenario: string) {
  const topics: Topic[] = TOPIC_TITLES.map((title, index) => ({
    id: `bank-${index + 1}`,
    title,
    description: '',
    guiding_questions: index === 1 ? ['公平的選擇需要什麼條件？'] : [],
    is_active: index !== 1 && index !== 8,
    title_pending: false,
    pending_questions: [],
  }))
  const firstRead = scenario === 'retry'
    ? new Promise<void>((resolve) => window.addEventListener(RELEASE_TOPIC_BANK_READ, () => resolve(), { once: true }))
    : null
  const failure = () => HttpResponse.json({ error: { code: 'internal', request_id: 'e2e-topic-bank' } }, { status: 500 })

  worker.use(
    http.get('/api/topics', async () => {
      if (firstRead) {
        await firstRead
        return sessionStorage.getItem(TOPIC_BANK_RETRY_READY) ? HttpResponse.json([]) : failure()
      }
      return HttpResponse.json(topics)
    }),
    http.patch<{ id: string }, Pick<Topic, 'is_active'>>('/api/topics/:id', async ({ request, params }) => {
      if (scenario === 'patch-error') return failure()
      const topic = topics.find(({ id }) => id === params.id)
      if (!topic) return new HttpResponse(null, { status: 404 })
      topic.is_active = (await request.json()).is_active
      return HttpResponse.json(topic)
    }),
    http.get('/api/topics/:id/books', () => HttpResponse.json([])),
    http.get('/api/book-works', () => HttpResponse.json([])),
    http.get('/api/topics/:id/dimensions', () => HttpResponse.json({
      scale: 'legacy', dimensions: null, locked: false, pending_languages: [],
    })),
  )
}
