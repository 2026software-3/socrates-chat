import { http, HttpResponse } from 'msw'
import type { SetupWorker } from 'msw/browser'
import type { Topic } from '@/lib/types'

import { LONG_FORM_QUESTIONS, RELEASE_TOPIC_BANK_READ, TOPIC_BANK_RETRY_READY, TOPIC_TITLES } from './e2e-topic-bank-data'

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
  if (scenario === 'long-form') {
    const translate = (language: string) => Object.fromEntries([
      ['title', `${language} title`],
      ...LONG_FORM_QUESTIONS.map((question, i) => [`q:${question}`, `${language} guiding question ${i + 1}`]),
    ])
    Object.assign(topics[0]!, { guiding_questions: LONG_FORM_QUESTIONS, translations: { en: translate('English'), es: translate('Spanish') } })
  }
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
    http.post<never, Partial<Topic>>('/api/topics', async ({ request }) => {
      const created: Topic = { id: `bank-${topics.length + 1}`, title: '', description: '', guiding_questions: [], is_active: true, title_pending: false, pending_questions: [], ...await request.json() }
      topics.push(created)
      return HttpResponse.json(created, { status: 201 })
    }),
    http.patch<{ id: string }, Partial<Topic>>('/api/topics/:id', async ({ request, params }) => {
      if (scenario === 'patch-error') return failure()
      const topic = topics.find(({ id }) => id === params.id)
      if (!topic) return new HttpResponse(null, { status: 404 })
      Object.assign(topic, await request.json())
      return HttpResponse.json(topic)
    }),
    http.get('/api/topics/:id/books', () => HttpResponse.json([])),
    http.get('/api/book-works', () => HttpResponse.json([])),
    http.get('/api/topics/:id/dimensions', () => HttpResponse.json({
      scale: 'legacy', dimensions: null, locked: false, pending_languages: [],
    })),
  )
}
