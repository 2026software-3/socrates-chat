import { screen, waitFor, within } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { http, HttpResponse } from 'msw'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { LangSwitcher } from '@/components/lang-switcher'
import { SummariesPage } from '@/features/teacher/summaries-page'
import { mockClassrooms, renderTeacherPage, ROOM_A } from '@/features/teacher/test-helpers'
import type { Page, TeacherSummary } from '@/lib/types'
import { apiError, makeMe } from '@/test/render'
import { server } from '@/test/server'

function row(over: Partial<TeacherSummary> = {}): TeacherSummary {
  return {
    conversation_id: 'c1',
    classroom_id: 'room-1',
    activity_id: null,
    topic_id: null,
    activity_completed: false,
    title: '電車難題',
    ended_at: '2026-03-05T10:00:00Z',
    student_user_id: 's1',
    student_name: '王小明',
    student_email: 'ming@example.com',
    language: 'zh-TW',
    stance: '應該拉桿',
    reasons: '拯救較多人',
    translation_pending: false,
    ...over,
  }
}

function page(items: TeacherSummary[], next_cursor: string | null = null): Page<TeacherSummary> {
  return { items, next_cursor }
}

const rows = [
  row(),
  row({
    conversation_id: 'c2',
    title: '自由意志',
    student_user_id: 's2',
    student_name: null,
    student_email: 'anon@example.com',
    stance: null,
    reasons: null,
  }),
]

beforeEach(() => {
  mockClassrooms()
  server.use(http.get('/api/topics', () => HttpResponse.json([
    { id: 't1', title: '電車難題', description: '', is_active: true, title_pending: false, pending_questions: [] },
  ])))
})

afterEach(() => {
  server.events.removeAllListeners()
  delete (globalThis as Record<string, unknown>).Translator
})

function cardOf(el: HTMLElement): HTMLElement {
  const li = el.closest('li')
  if (!li) throw new Error('card not found')
  return li
}

function setup(data: TeacherSummary[] = rows) {
  server.use(http.get('/api/summaries', () => HttpResponse.json(page(data))))
  return renderTeacherPage(<SummariesPage />)
}

describe('summary filters', () => {
  async function select(name: string, option: string) {
    const trigger = await screen.findByRole('combobox', { name })
    await waitFor(() => expect(trigger).toBeEnabled())
    trigger.focus()
    await userEvent.keyboard('{Enter}')
    await userEvent.click(await screen.findByRole('option', { name: option }))
  }

  it('combines classroom, topic title and submitted search, resetting the cursor on every change', async () => {
    const queries: URLSearchParams[] = []
    server.use(http.get('/api/summaries', ({ request }) => {
      const params = new URL(request.url).searchParams
      queries.push(params)
      return HttpResponse.json(params.has('cursor') ? page([rows[1]!]) : page([rows[0]!], 'next'))
    }))
    renderTeacherPage(<SummariesPage />)
    const next = async () => {
      await userEvent.click(await screen.findByRole('button', { name: '下一頁' }))
      await screen.findByText('anon@example.com')
    }
    await next()
    await select('教室', '2026 春季班')
    await next()
    await select('題目', '電車難題')
    await next()
    await userEvent.type(screen.getByLabelText('搜尋學生或題目'), '  小明  {enter}')
    await screen.findByText('王小明')
    expect(queries.at(-1)?.get('classroom_id')).toBe(ROOM_A)
    expect(queries.at(-1)?.get('topic')).toBe('電車難題')
    expect(queries.at(-1)?.get('q')).toBe('小明')
    expect(queries.map(p => p.get('cursor'))).toEqual([null, 'next', null, 'next', null, 'next', null])
    expect(queries.some(p => p.has('student'))).toBe(false)
    await next()
    await userEvent.click(screen.getByRole('button', { name: '清除條件' }))
    await screen.findByText('王小明')
    expect([...queries.at(-1)!.keys()]).toEqual(['language'])
    expect(screen.getByLabelText('搜尋學生或題目')).toHaveValue('')
  })

  it('lists topics in the interface language but filters by the original title', async () => {
    const topics: (string | null)[] = []
    server.use(
      http.get('/api/topics', () => HttpResponse.json([
        { id: 't1', title: '電車難題', description: '', is_active: true, title_pending: false, pending_questions: [], translations: { en: { title: 'The trolley problem' } } },
        { id: 't2', title: '自由意志', description: '', is_active: true, title_pending: false, pending_questions: [] },
      ])),
      http.get('/api/summaries', ({ request }) => {
        topics.push(new URL(request.url).searchParams.get('topic'))
        return HttpResponse.json(page(rows))
      }),
    )
    renderTeacherPage(<SummariesPage />, 'en')
    await select('Topic', 'The trolley problem')
    await waitFor(() => expect(topics.at(-1)).toBe('電車難題'))
    expect(screen.getByRole('combobox', { name: 'Topic' })).toHaveTextContent('The trolley problem')
    await select('Topic', '自由意志')
    await waitFor(() => expect(topics.at(-1)).toBe('自由意志'))
  })

  it.each(['invalid_filter', 'empty'])('allows clearing %s without retrying the same filter', async state => {
    server.use(http.get('/api/summaries', ({ request }) => {
      if (!new URL(request.url).searchParams.has('topic')) return HttpResponse.json(page(rows))
      return state === 'empty' ? HttpResponse.json(page([])) : apiError(400, 'invalid_filter')
    }))
    renderTeacherPage(<SummariesPage />)
    await select('題目', '電車難題')
    await screen.findByText(state === 'empty' ? '沒有符合的總結。' : '篩選條件不正確。')
    expect(screen.queryByRole('button', { name: '重試' })).not.toBeInTheDocument()
    await userEvent.click(screen.getByRole('button', { name: '清除條件' }))
    expect(await screen.findByText('王小明')).toBeVisible()
  })
})

describe('SummariesPage classification', () => {
  it('shows the claim, and the masked claim for admins as-is', async () => {
    server.use(
      http.get('/api/summaries', () =>
        HttpResponse.json(
          page([
            row({ claim: '該拉桿' }),
            row({ conversation_id: 'c9', title: '管理者視角', claim: 'message' }),
          ]),
        ),
      ),
    )
    renderTeacherPage(<SummariesPage />)
    const card = (await screen.findByText('電車難題')).closest('li') as HTMLElement
    expect(within(card).getByText('該拉桿')).toBeInTheDocument()
    const masked = screen.getByText('管理者視角').closest('li') as HTMLElement
    expect(within(masked).getByText('message')).toBeInTheDocument()
  })

  it('does not show a school or framework label on summaries', async () => {
    setup([row({ claim: '該拉桿' })])
    const card = cardOf(await screen.findByText('該拉桿'))
    expect(within(card).queryByText(/倫理|學派|義務論|效益主義/)).not.toBeInTheDocument()
  })
})

describe('on-device final claims', () => {
  const claim = '合成主張不可傳送'
  const translation = { language: 'en' as const, stance: 'Pull the lever', reasons: 'Save more people' }

  afterEach(() => {
    Reflect.deleteProperty(navigator, 'userAgentData')
  })

  function browser(brand: string, translate: (text: string) => Promise<string>) {
    Object.defineProperty(navigator, 'userAgentData', { configurable: true, value: { brands: [{ brand }] } })
    Object.assign(globalThis, { Translator: { availability: async () => 'available', create: async () => ({ translate }) } })
  }

  it('keeps saved translations visible while translating only the claim and restores the whole original', async () => {
    let finish!: (text: string) => void
    const pending = new Promise<string>(resolve => { finish = resolve })
    const translate = vi.fn(() => pending)
    browser('Google Chrome', translate)
    server.use(http.get('/api/summaries', () => HttpResponse.json(page([row({ claim, translation })]))))
    renderTeacherPage(<SummariesPage />, 'en')
    const card = within(cardOf(await screen.findByText(translation.stance)))
    expect(card.getByText(translation.reasons)).toBeInTheDocument()
    await waitFor(() => expect(translate.mock.calls).toEqual([[claim]]))
    finish('Synthetic final position')
    expect(await card.findByText('Synthetic final position')).toBeInTheDocument()
    expect(card.queryByText('Original')).not.toBeInTheDocument()
    await userEvent.click(card.getByRole('button', { name: 'Show original' }))
    expect(card.getByText(claim)).toBeInTheDocument()
    expect(card.getByText('應該拉桿')).toBeInTheDocument()
    expect(card.queryByText('Synthetic final position')).not.toBeInTheDocument()
  })

  it.each(['Google Chrome', 'Microsoft Edge'])('keeps the original claim labeled and out of every backend request in %s', async brand => {
    const translate = vi.fn(async () => { throw new Error('unavailable') })
    browser(brand, translate)
    const requests: Request[] = []
    server.events.on('request:start', ({ request }) => { requests.push(request.clone()) })
    server.use(
      http.get('/api/summaries', () => HttpResponse.json(page([row({ claim })]))),
      http.post('/api/summaries/c1/translation', () => HttpResponse.json(translation)),
    )
    renderTeacherPage(<SummariesPage />, 'en')
    const card = within(cardOf(await screen.findByText(claim)))
    await userEvent.click(card.getByRole('button', { name: 'Translate to English' }))
    expect(await card.findByText(translation.stance)).toBeInTheDocument()
    expect(card.getByText(translation.reasons)).toBeInTheDocument()
    expect(card.getByText('Original')).toBeInTheDocument()
    expect(card.getByText(claim)).toBeInTheDocument()
    expect(translate.mock.calls.flat()).toEqual(brand === 'Google Chrome' ? ['應該拉桿', '拯救較多人', claim] : ['應該拉桿', '拯救較多人'])
    const posts = requests.filter(request => request.method === 'POST')
    expect(posts.map(request => new URL(request.url).pathname)).toEqual(['/api/summaries/c1/translation'])
    expect(posts[0]!.body).toBeNull()
    for (const request of requests) {
      expect(decodeURIComponent(request.url) + JSON.stringify(Object.fromEntries(request.headers.entries())) + await request.text()).not.toContain(claim)
    }
  })
})

describe('SummariesPage', () => {
  it('reloads saved translations when a different account language is saved', async () => {
    let english = false
    server.use(
      http.get('/api/summaries', () => HttpResponse.json(page([row({
        translation: english ? { language: 'en', stance: 'Pull the lever', reasons: 'Save more people' } : null,
      })]))),
      http.patch('/api/me', () => {
        english = true
        return HttpResponse.json(makeMe({ teacher: true }, { language: 'en' }))
      }),
    )
    renderTeacherPage(<><LangSwitcher /><SummariesPage /></>)

    expect(await screen.findByText('應該拉桿')).toBeInTheDocument()
    await userEvent.selectOptions(screen.getByRole('combobox', { name: '語言' }), 'en')
    expect(await screen.findByText('Pull the lever')).toBeInTheDocument()
  })

  it('shows the saved account-language translation first and keeps the original available', async () => {
    const translation = { language: 'es' as const, stance: 'Movería la palanca', reasons: 'Salvar a más personas' }
    const backend = vi.fn()
    server.use(
      http.get('/api/summaries', () => HttpResponse.json(page([{ ...row(), translation }]))),
      http.post('/api/summaries/c1/translation', backend),
    )
    renderTeacherPage(<SummariesPage />, 'es')

    const card = cardOf(await screen.findByText(translation.stance))
    expect(within(card).getByText(translation.reasons)).toBeInTheDocument()
    expect(within(card).queryByText('應該拉桿')).not.toBeInTheDocument()
    await userEvent.click(within(card).getByRole('button', { name: 'Mostrar original' }))
    expect(within(card).getByText('應該拉桿')).toBeInTheDocument()
    expect(backend).not.toHaveBeenCalled()
  })

  it('uses the browser translator before the backend AI fallback', async () => {
    const backend = vi.fn(() => HttpResponse.json({
      language: 'en',
      stance: 'Server stance',
      reasons: 'Server reasons',
    }))
    const translate = vi.fn(async (text: string) => ({
      應該拉桿: 'Browser stance',
      拯救較多人: 'Browser reasons',
    })[text] ?? text)
    const create = vi.fn(async () => ({ translate, destroy: vi.fn() }))
    const availability = vi.fn(async () => 'available')
    Object.assign(globalThis, { Translator: { availability, create } })
    server.use(
      http.get('/api/summaries', () => HttpResponse.json(page([row()]))),
      http.post('/api/summaries/c1/translation', backend),
    )
    renderTeacherPage(<SummariesPage />, 'en')
    const card = cardOf(await screen.findByText('應該拉桿'))

    await userEvent.click(within(card).getByRole('button', { name: 'Translate to English' }))
    expect(await within(card).findByText('Browser stance')).toBeInTheDocument()
    expect(within(card).getByText('Browser reasons')).toBeInTheDocument()
    expect(availability).toHaveBeenCalledWith({ sourceLanguage: 'zh-TW', targetLanguage: 'en' })
    expect(create).toHaveBeenCalledWith(expect.objectContaining({ sourceLanguage: 'zh-TW', targetLanguage: 'en' }))
    expect(translate).toHaveBeenCalledTimes(2)
    expect(backend).not.toHaveBeenCalled()
  })

  it('translates a foreign-language summary on demand and can return to the original', async () => {
    let calls = 0
    const create = vi.fn()
    Object.assign(globalThis, {
      Translator: {
        availability: vi.fn(async () => 'unavailable'),
        create,
      },
    })
    server.use(
      http.get('/api/summaries', () => HttpResponse.json(page([row()]))),
      http.post('/api/summaries/c1/translation', () => {
        calls += 1
        return HttpResponse.json({
          language: 'en',
          stance: 'Would pull the lever',
          reasons: 'Save more people',
        })
      }),
    )
    renderTeacherPage(<SummariesPage />, 'en')
    const card = cardOf(await screen.findByText('應該拉桿'))

    await userEvent.click(within(card).getByRole('button', { name: 'Translate to English' }))
    expect(await within(card).findByText('Would pull the lever')).toBeInTheDocument()
    expect(within(card).getByText('Save more people')).toBeInTheDocument()
    expect(within(card).queryByText('應該拉桿')).not.toBeInTheDocument()
    expect(calls).toBe(1)
    expect(create).not.toHaveBeenCalled()

    await userEvent.click(within(card).getByRole('button', { name: 'Show original' }))
    expect(within(card).getByText('應該拉桿')).toBeInTheDocument()
    expect(within(card).getByText('拯救較多人')).toBeInTheDocument()
  })

  it('translates as a background job: waits for the job, then shows the saved translation (S-20)', async () => {
    let polls = 0
    let posts = 0
    Object.assign(globalThis, { Translator: { availability: vi.fn(async () => 'unavailable'), create: vi.fn() } })
    server.use(
      http.get('/api/summaries', () => HttpResponse.json(page([row()]))),
      http.post('/api/summaries/c1/translation', () => {
        posts += 1
        return posts === 1
          ? HttpResponse.json({ job_id: 'j1', status: 'pending' }, { status: 202 })
          : HttpResponse.json({ language: 'en', stance: 'Would pull the lever', reasons: 'Save more people' })
      }),
      http.get('/api/ai-jobs/j1', () => HttpResponse.json({ status: polls++ < 1 ? 'pending' : 'ready' })),
    )
    renderTeacherPage(<SummariesPage />, 'en')
    const card = cardOf(await screen.findByText('應該拉桿'))

    await userEvent.click(within(card).getByRole('button', { name: 'Translate to English' }))
    expect(await within(card).findByRole('button', { name: 'Translating…' })).toBeDisabled()
    expect(await within(card).findByText('Would pull the lever', {}, { timeout: 8000 })).toBeInTheDocument()
    expect(within(card).getByText('Save more people')).toBeInTheDocument()
    expect(posts).toBe(2)
  }, 15_000)

  it('shows the error when the background translation job fails', async () => {
    Object.assign(globalThis, { Translator: { availability: vi.fn(async () => 'unavailable'), create: vi.fn() } })
    server.use(
      http.get('/api/summaries', () => HttpResponse.json(page([row()]))),
      http.post('/api/summaries/c1/translation', () => HttpResponse.json({ job_id: 'j2', status: 'pending' }, { status: 202 })),
      http.get('/api/ai-jobs/j2', () => HttpResponse.json({ status: 'failed', error_code: 'ai_unavailable' })),
    )
    renderTeacherPage(<SummariesPage />, 'en')
    const card = cardOf(await screen.findByText('應該拉桿'))

    await userEvent.click(within(card).getByRole('button', { name: 'Translate to English' }))
    expect(await within(card).findByRole('alert')).toHaveTextContent('The AI is temporarily unavailable.')
    expect(within(card).getByRole('button', { name: 'Translate to English' })).toBeEnabled()
  })

  it('keeps the original visible when translation fails and allows retrying', async () => {
    let calls = 0
    Object.assign(globalThis, {
      Translator: {
        availability: vi.fn(async () => 'available'),
        create: vi.fn(async () => {
          throw new Error('language pack download failed')
        }),
      },
    })
    server.use(
      http.get('/api/summaries', () => HttpResponse.json(page([row()]))),
      http.post('/api/summaries/c1/translation', () => {
        calls += 1
        return calls === 1
          ? apiError(502, 'ai_unavailable')
          : HttpResponse.json({ language: 'en', stance: 'Would pull the lever', reasons: 'Save more people' })
      }),
    )
    renderTeacherPage(<SummariesPage />, 'en')
    const card = cardOf(await screen.findByText('應該拉桿'))

    await userEvent.click(within(card).getByRole('button', { name: 'Translate to English' }))
    expect(await within(card).findByRole('alert')).toHaveTextContent('The AI is temporarily unavailable.')
    expect(within(card).getByText('應該拉桿')).toBeInTheDocument()

    await userEvent.click(within(card).getByRole('button', { name: 'Translate to English' }))
    expect(await within(card).findByText('Would pull the lever')).toBeInTheDocument()
    expect(within(card).queryByRole('alert')).not.toBeInTheDocument()
  })

  it('shows a Vedute summary card with the student number and accessible actions', async () => {
    setup([{ ...row(), student_number: '41147001' }])
    const card = cardOf(await screen.findByText('王小明'))
    expect(within(card).getByText('41147001')).toBeVisible()
    expect(card).toHaveClass('border-ink', 'bg-surface')
    expect(within(card).getByRole('link', { name: '查看完整對話' })).toHaveClass('vedute-button')
    expect(screen.getByLabelText('搜尋學生或題目')).toHaveClass('vedute-input')
    expect(screen.getByRole('button', { name: '搜尋' })).toHaveClass('vedute-button')
  })

  it('lists student, topic, localized date and the stance and reasons', async () => {
    setup()
    const card = cardOf(await screen.findByText('王小明'))
    expect(within(card).getByText('ming@example.com')).toBeInTheDocument()
    expect(within(card).getByText('電車難題')).toBeInTheDocument()
    expect(within(card).getByText(/結束於 2026 年 3 月 5 日/)).toBeInTheDocument()
    expect(within(card).getByText('應該拉桿')).toBeInTheDocument()
    expect(within(card).getByText('拯救較多人')).toBeInTheDocument()
  })

  it('shows placeholders for a missing name and empty fields', async () => {
    setup()
    const card = cardOf(await screen.findByText('anon@example.com'))
    expect(within(card).getByText('（未提供姓名）')).toBeInTheDocument()
    expect(within(card).getAllByText('（無內容）')).toHaveLength(2)
  })

  it('links each summary to the full conversation without fetching it on the list', async () => {
    const seen: string[] = []
    server.events.on('request:start', ({ request }) => {
      seen.push(new URL(request.url).pathname)
    })
    setup()
    await screen.findByText('王小明')
    const card = cardOf(screen.getByText('王小明'))
    expect(within(card).getByRole('link', { name: '查看完整對話' })).toHaveAttribute(
      'href',
      '/teacher/classrooms/room-1/conversations/c1',
    )
    expect(screen.queryByText(/看不到學生的對話原文/)).not.toBeInTheDocument()
    expect(seen.some((p) => p.includes('/messages') || p.startsWith('/api/conversations'))).toBe(false)
  })

  it('sends the search to the API and shows the server results, not a client-side filter', async () => {
    const seen: (string | null)[] = []
    server.use(
      http.get('/api/summaries', ({ request }) => {
        const q = new URL(request.url).searchParams.get('q')
        seen.push(q)
        return HttpResponse.json(page(q ? [rows[1]!] : [rows[0]!]))
      }),
    )
    renderTeacherPage(<SummariesPage />)
    await screen.findByText('王小明')
    await userEvent.type(screen.getByLabelText('搜尋學生或題目'), '  anon@  {enter}')
    expect(await screen.findByText('anon@example.com')).toBeInTheDocument()
    expect(screen.queryByText('王小明')).not.toBeInTheDocument()
    expect(seen).toEqual([null, 'anon@'])
  })

  it('shows the no-match state, keeps the search box, and clearing it restores the list', async () => {
    server.use(
      http.get('/api/summaries', ({ request }) => {
        const q = new URL(request.url).searchParams.get('q')
        return HttpResponse.json(page(q ? [] : rows))
      }),
    )
    renderTeacherPage(<SummariesPage />)
    await screen.findByText('王小明')
    const search = screen.getByLabelText('搜尋學生或題目')
    await userEvent.type(search, 'nothing-here{enter}')
    expect(await screen.findByText('沒有符合的總結。')).toBeInTheDocument()
    expect(screen.queryByText('還沒有學生完成對話。')).not.toBeInTheDocument()
    await userEvent.clear(search)
    await userEvent.keyboard('{enter}')
    expect(await screen.findByText('王小明')).toBeInTheDocument()
  })

  it('goes back to the first page when the search changes', async () => {
    const seen: { cursor: string | null; q: string | null }[] = []
    server.use(
      http.get('/api/summaries', ({ request }) => {
        const params = new URL(request.url).searchParams
        seen.push({ cursor: params.get('cursor'), q: params.get('q') })
        if (params.get('q')) return HttpResponse.json(page([rows[1]!]))
        return HttpResponse.json(params.get('cursor') ? page([rows[1]!]) : page([rows[0]!], 'c2'))
      }),
    )
    renderTeacherPage(<SummariesPage />)
    await screen.findByText('王小明')
    await userEvent.click(screen.getByRole('button', { name: '下一頁' }))
    await screen.findByText('anon@example.com')
    expect(screen.getByRole('button', { name: '上一頁' })).toBeInTheDocument()
    await userEvent.type(screen.getByLabelText('搜尋學生或題目'), 'anon{enter}')
    await waitFor(() => expect(seen.at(-1)).toEqual({ cursor: null, q: 'anon' }))
    expect(screen.queryByRole('button', { name: '上一頁' })).not.toBeInTheDocument()
  })

  it('renders the admin masking string as is', async () => {
    setup([row({ stance: 'message', reasons: 'message' })])
    const card = cardOf(await screen.findByText('王小明'))
    expect(within(card).getAllByText('message')).toHaveLength(2)
  })

  it('shows loading, then the empty state', async () => {
    setup([])
    expect(screen.getByRole('status')).toBeInTheDocument()
    expect(document.querySelector('[aria-busy="true"] .vedute-skeleton')).toBeInTheDocument()
    expect(await screen.findByText('還沒有學生完成對話。')).toBeInTheDocument()
  })

  it('shows an error and retries', async () => {
    let calls = 0
    server.use(
      http.get('/api/summaries', () => {
        calls += 1
        return calls === 1 ? apiError(403, 'forbidden') : HttpResponse.json(page(rows))
      }),
    )
    renderTeacherPage(<SummariesPage />)
    expect(await screen.findByText('你沒有權限執行這個操作。')).toBeInTheDocument()
    expect(screen.getByRole('alert')).toHaveClass('vedute-alert')
    await userEvent.click(screen.getByRole('button', { name: '重試' }))
    expect(await screen.findByText('王小明')).toBeInTheDocument()
  })

  it('navigates next and previous pages using the opaque cursor', async () => {
    const cursors: (string | null)[] = []
    server.use(
      http.get('/api/summaries', ({ request }) => {
        const cursor = new URL(request.url).searchParams.get('cursor')
        cursors.push(cursor)
        return HttpResponse.json(cursor ? page([rows[1]!]) : page([rows[0]!], 'opaque+/='))
      }),
    )
    renderTeacherPage(<SummariesPage />)
    await screen.findByText('王小明')
    expect(screen.queryByRole('button', { name: '上一頁' })).not.toBeInTheDocument()
    await userEvent.click(screen.getByRole('button', { name: '下一頁' }))
    expect(await screen.findByText('anon@example.com')).toBeInTheDocument()
    expect(screen.queryByText('王小明')).not.toBeInTheDocument()
    expect(screen.queryByRole('button', { name: '下一頁' })).not.toBeInTheDocument()
    await userEvent.click(screen.getByRole('button', { name: '上一頁' }))
    expect(await screen.findByText('王小明')).toBeInTheDocument()
    expect(cursors).toEqual([null, 'opaque+/=', null])
  })

  it('retries an invalid cursor from the first page instead of the same cursor', async () => {
    const cursors: (string | null)[] = []
    server.use(
      http.get('/api/summaries', ({ request }) => {
        const cursor = new URL(request.url).searchParams.get('cursor')
        cursors.push(cursor)
        return cursor ? apiError(400, 'invalid_cursor') : HttpResponse.json(page([rows[0]!], 'stale'))
      }),
    )
    renderTeacherPage(<SummariesPage />)
    await userEvent.click(await screen.findByRole('button', { name: '下一頁' }))
    expect(await screen.findByText('分頁連結已失效，請重新開啟列表。')).toBeInTheDocument()
    await userEvent.click(screen.getByRole('button', { name: '重試' }))
    expect(await screen.findByText('王小明')).toBeInTheDocument()
    expect(screen.queryByRole('button', { name: '上一頁' })).not.toBeInTheDocument()
    expect(cursors).toEqual([null, 'stale', null])
  })

  it('formats the date in the active language', async () => {
    server.use(http.get('/api/summaries', () => HttpResponse.json(page([row()]))))
    renderTeacherPage(<SummariesPage />, 'en')
    expect(await screen.findByText(/Ended Mar 5, 2026/)).toBeInTheDocument()
  })
})
