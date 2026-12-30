import { http, HttpResponse } from 'msw'
import type { SetupWorker } from 'msw/browser'
import type { Topic } from '@/lib/types'

import { LONG_FORM_QUESTIONS, RELEASE_TOPIC_BANK_READ, TOPIC_BANK_RETRY_READY, TOPIC_TITLES } from './e2e-topic-bank-data'

type Language = 'zh-TW' | 'en' | 'es'
type Localized = { zh_tw: string; en: string; es: string }
type DimensionsEdit = { language: Language; dimensions: { name: string; description: string; rubric?: string[] }[] }
type Dimensions = {
  scale: 'legacy' | 'stance'
  dimensions: { id: string; name: Localized; description: Localized; rubric: string[] }[] | null
  locked: boolean
  prompt_version?: string
  rubric_language?: Language
  pending_languages: Language[]
}

const PENDING_DIMENSIONS: Dimensions = { scale: 'legacy', dimensions: null, locked: false, pending_languages: [] }

/** 西班牙文還沒翻譯好，先放原文。 */
const readyDimensions = (locked: boolean): Dimensions => ({
  scale: 'stance',
  dimensions: ['少數人的利益應該優先保障', '規則應該對所有人一致', '結果比動機重要', '受影響的人應該參與決定', '個人可以拒絕不合理的規則', '決定的理由應該公開'].map((name, i) => ({
    id: `d${i + 1}`,
    name: { zh_tw: name, en: `Synthetic proposition ${i + 1}`, es: name },
    description: { zh_tw: `你是否贊成「${name}」。`, en: `Whether you agree with proposition ${i + 1}.`, es: `你是否贊成「${name}」。` },
    rubric: ['強烈反對', '有點反對', '不在乎', '有點贊成', '強烈贊成'].map((level) => `${level}：${name}`),
  })),
  locked,
  prompt_version: 'topic-stance-dimensions-v3',
  rubric_language: 'zh-TW',
  pending_languages: ['es'],
})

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
  if (scenario === 'long-form' || scenario.startsWith('dimensions')) {
    const translate = (language: string) => Object.fromEntries([
      ['title', `${language} title`],
      ...LONG_FORM_QUESTIONS.map((question, i) => [`q:${question}`, `${language} guiding question ${i + 1}`]),
    ])
    Object.assign(topics[0]!, { guiding_questions: LONG_FORM_QUESTIONS, translations: { en: translate('English'), es: translate('Spanish') } })
  }
  let dimensions = scenario.startsWith('dimensions') ? readyDimensions(scenario === 'dimensions-locked') : PENDING_DIMENSIONS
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
    http.get('/api/topics/:id/dimensions', () => HttpResponse.json(dimensions)),
    http.post('/api/topics/:id/dimensions/retry', failure),
    http.patch<{ id: string }, DimensionsEdit>('/api/topics/:id/dimensions', async ({ request }) => {
      const { language, dimensions: edits } = await request.json()
      const key = language === 'zh-TW' ? 'zh_tw' : language
      dimensions = { ...dimensions, dimensions: dimensions.dimensions?.map((dimension, i) => ({
        ...dimension,
        name: { ...dimension.name, [key]: edits[i]!.name },
        description: { ...dimension.description, [key]: edits[i]!.description },
        rubric: edits[i]!.rubric ?? dimension.rubric,
      })) ?? null }
      return HttpResponse.json(dimensions)
    }),
  )
}
