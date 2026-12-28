import { screen, waitFor, within } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { http, HttpResponse, type HttpResponseResolver } from 'msw'
import { describe, expect, it } from 'vitest'
import { formatDate } from '@/lib/format'
import type { Roles, Transcript } from '@/lib/types'
import { apiError, makeMe, mockMe, renderApp } from '@/test/render'
import { server } from '@/test/server'

function transcript(over: Partial<Transcript> = {}): Transcript {
  return {
    conversation_id: 'c1',
    classroom_id: 'room-1',
    title: '電車難題',
    language: 'zh-TW',
    ended_at: '2026-03-05T10:00:00Z',
    student_user_id: 's1',
    student_name: '王小明',
    messages: [
      { id: 'm1', role: 'student', content: '我會拉桿。', source: 'text', question_type: null, created_at: '2026-03-05T09:00:00Z' },
      { id: 'm2', role: 'ai', content: '為什麼五個人比一個人重要？', source: 'text', question_type: 'clarify', created_at: '2026-03-05T09:00:05Z' },
      { id: 'm3', role: 'student', content: '因為傷害較少。', source: 'speech-browser', question_type: null, created_at: '2026-03-05T09:01:00Z' },
    ],
    ...over,
  }
}

function setup(data: Transcript | Response | HttpResponseResolver = transcript(), roles: Partial<Roles> = { teacher: true }, prefix = '/teacher') {
  server.use(
    http.get('/api/summaries/c1/messages', typeof data === 'function' ? data : () => (data instanceof Response ? data : HttpResponse.json(data))),
    http.get('/api/classrooms', () => HttpResponse.json([])),
  )
  mockMe(makeMe(roles))
  return renderApp(null, { route: `${prefix}/classrooms/room-1/conversations/c1` })
}

describe('TranscriptPage', () => {
  it('shows the whole conversation in order, labelled by who spoke', async () => {
    setup()
    expect(await screen.findByRole('heading', { name: /電車難題/ })).toBeInTheDocument()
    const items = within(screen.getByRole('list', { name: '對話原文' })).getAllByRole('listitem')
    expect(items).toHaveLength(3)
    expect(within(items[0]!).getByText('王小明')).toBeInTheDocument()
    expect(within(items[0]!).getByText('我會拉桿。')).toBeInTheDocument()
    expect(within(items[1]!).getByText('蘇格拉底')).toBeInTheDocument()
    expect(within(items[1]!).getByText('為什麼五個人比一個人重要？')).toBeInTheDocument()
    expect(within(items[2]!).getByText('王小明')).toBeInTheDocument()
    expect(within(items[2]!).getByText('因為傷害較少。')).toBeInTheDocument()
    expect(within(items[2]!).getByText(/語音轉文字/)).toBeInTheDocument()
    expect(screen.getByText(`結束於 ${formatDate(transcript().ended_at, 'zh-TW')}`)).toBeVisible()
  })

  it('keeps speaker labels outside the shared message surface and preserves paragraph breaks', async () => {
    const data = transcript()
    const content = '我同意。\n\n但為什麼？'
    data.messages[0]!.content = content
    setup(data)
    const list = await screen.findByRole('list', { name: '對話原文' })
    const items = within(list).getAllByRole('listitem')
    for (const [index, name, speaker] of [[0, '王小明', 'student'], [1, '蘇格拉底', 'socrates']] as const) {
      const item = items[index]!
      const body = within(item).getByText(data.messages[index]!.content, { normalizer: text => text })
      const surface = body.closest('.vedute-dialogue-text')
      const bubble = item.querySelector('.vedute-dialogue-bubble')
      expect(bubble).toHaveAttribute('data-speaker', speaker)
      expect(bubble).toHaveClass('text-left')
      expect(surface).toContainElement(body)
      expect(surface).not.toContainElement(within(item).getByText(name))
      expect(body).toHaveClass('whitespace-pre-wrap')
      expect(body.textContent).toBe(data.messages[index]!.content)
    }
  })

  it('is read-only: no message box or mutation controls', async () => {
    setup()
    await screen.findByRole('heading', { name: /電車難題/ })
    expect(screen.queryByRole('textbox')).not.toBeInTheDocument()
    expect(screen.queryByRole('button', { name: /送出|傳送|編輯|刪除/u })).not.toBeInTheDocument()
    expect(screen.queryByRole('link', { name: /送出|傳送|編輯|刪除/u })).not.toBeInTheDocument()
  })

  it('links back to the student page in the same classroom', async () => {
    setup()
    await screen.findByRole('heading', { name: /電車難題/ })
    expect(screen.getByRole('link', { name: '王小明' })).toHaveAttribute('href', '/teacher/classrooms/room-1/students/s1')
  })

  it('shows the fixed string for an admin without any original text', async () => {
    const masked = transcript({
      messages: transcript().messages.map((m) => ({ ...m, content: 'message' })),
    })
    setup(masked, { admin: true }, '/admin')
    await screen.findByRole('heading', { name: /電車難題/ })
    expect(screen.getAllByText('message')).toHaveLength(3)
    expect(screen.queryByText('我會拉桿。')).not.toBeInTheDocument()
  })

  it('shows the not-found error when the conversation is not available to this teacher', async () => {
    setup(apiError(404, 'not_found'))
    expect(await screen.findByRole('alert')).toHaveTextContent('找不到資料。')
    expect(screen.queryByRole('list', { name: '對話原文' })).not.toBeInTheDocument()
  })
})

describe('Vedute transcript states', () => {
  it('shows a Vedute skeleton while the transcript request is pending', async () => {
    let requested = false
    let release!: () => void
    const response = new Promise<void>((resolve) => { release = resolve })
    const { container } = setup(async () => {
      requested = true
      await response
      return HttpResponse.json(transcript())
    })

    let skeleton: Element | null = null
    try {
      await waitFor(() => expect(requested).toBe(true))
      skeleton = container.querySelector('[aria-busy="true"] .vedute-skeleton')
    } finally {
      release()
    }
    expect(await screen.findByRole('heading', { name: /電車難題/ })).toBeVisible()
    expect(container.querySelector('.vedute-skeleton')).not.toBeInTheDocument()
    expect(skeleton).not.toBeNull()
  })

  it('uses a Vedute alert and retries the same conversation and language after a read failure', async () => {
    const requests: string[] = []
    let retry = false
    setup(({ request }) => {
      const url = new URL(request.url)
      requests.push(url.pathname + url.search)
      return retry ? HttpResponse.json(transcript()) : apiError(500, 'internal')
    })

    const alert = await screen.findByRole('alert')
    expect(alert).toHaveTextContent('系統發生錯誤，請稍後再試。')
    expect(screen.queryByRole('list', { name: '對話原文' })).not.toBeInTheDocument()
    retry = true
    await userEvent.click(within(alert).getByRole('button', { name: '重試' }))
    expect(await screen.findByRole('list', { name: '對話原文' })).toBeVisible()
    expect(requests.length).toBeGreaterThanOrEqual(2)
    expect(new Set(requests)).toEqual(new Set(['/api/summaries/c1/messages?language=zh-TW']))
    expect(alert).toHaveClass('vedute-alert')
  })

  it('explains a successful empty response without losing the read-only context', async () => {
    setup(transcript({ messages: [] }))
    await screen.findByRole('heading', { name: /電車難題/ })
    const page = within(screen.getByRole('main'))
    expect(page.getByText(/唯讀/u)).toBeVisible()
    expect(page.queryAllByRole('listitem')).toHaveLength(0)
    expect(screen.getByRole('link', { name: '王小明' })).toHaveAttribute('href', '/teacher/classrooms/room-1/students/s1')
    expect(page.queryByText(/(?:沒有|尚無).*(?:訊息|對話內容)/u)).toBeVisible()
  })

  it.each(['/teacher', '/admin'])('blocks student deep links under %s before requesting the transcript', async (prefix) => {
    let requests = 0
    setup(() => {
      requests += 1
      return HttpResponse.json(transcript())
    }, { student: true }, prefix)
    expect(await screen.findByRole('heading', { name: '你沒有權限執行這個操作。' })).toBeVisible()
    expect(screen.queryByRole('list', { name: '對話原文' })).not.toBeInTheDocument()
    expect(requests).toBe(0)
  })
})
