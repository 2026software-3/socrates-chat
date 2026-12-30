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
    turn_count: 1,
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

const insights = {
  conversation_id: 'c1', status: 'ready', stance: '我傾向拉桿', claim: '我仍有保留', reasons: '先減少傷亡',
}
const insightsPath = '/api/summaries/c1/insights'

function setup(data: Transcript | Response | HttpResponseResolver = transcript(), roles: Partial<Roles> = { teacher: true }, prefix = '/teacher') {
  server.use(
    http.get('/api/summaries/c1/messages', typeof data === 'function' ? data : () => (data instanceof Response ? data : HttpResponse.json(data))),
    http.get(insightsPath, () => HttpResponse.json(roles.admin
      ? { ...insights, stance: 'message', claim: 'message', reasons: 'message' }
      : insights)),
    http.get('/api/classrooms', () => HttpResponse.json([])),
  )
  mockMe(makeMe(roles))
  return renderApp(null, { route: `${prefix}/classrooms/room-1/conversations/c1` })
}

describe('TranscriptPage', () => {
  it('lets a teacher check a missing tree without generating it', async () => {
    setup()
    server.use(http.get('/api/summaries/c1/argument-tree', () => HttpResponse.json({
      status: 'missing', tree: null, prompt_version: null, completed_at: null,
    })))
    await userEvent.click(await screen.findByRole('link', { name: '查看邏輯樹' }))
    expect(await screen.findByText('學生尚未產生邏輯樹。')).toBeVisible()
    expect(screen.getByRole('link', { name: '返回對話原文' })).toHaveAttribute('href', '/teacher/classrooms/room-1/conversations/c1')
  })

  it.each(['/teacher', '/admin'])('hides the tree from administrators under %s', async (prefix) => {
    setup(transcript(), { teacher: true, admin: true }, prefix)
    await screen.findByRole('heading', { name: /電車難題/ })
    expect(screen.queryByRole('link', { name: '查看邏輯樹' })).toBeNull()
  })

  it('shows the whole conversation in order, labelled by who spoke', async () => {
    setup()
    expect(await screen.findByText('回合：1')).toBeVisible()
    expect(await screen.findByRole('heading', { name: /電車難題/ })).toBeInTheDocument()
    const items = within(screen.getByRole('list', { name: '對話原文' })).getAllByRole('listitem')
    expect(items).toHaveLength(3)
    expect(within(items[0]!).getByText('王小明')).toBeInTheDocument()
    expect(within(items[0]!).getByText('我會拉桿。')).toBeInTheDocument()
    expect(within(items[1]!).getByText('蘇格拉底')).toBeInTheDocument()
    expect(within(items[1]!).getByText('為什麼五個人比一個人重要？')).toBeInTheDocument()
    expect(within(items[2]!).getByText('王小明')).toBeInTheDocument()
    expect(within(items[2]!).getByText('因為傷害較少。')).toBeInTheDocument()
    expect(screen.queryByText(/／|^文字$|語音轉文字/u)).not.toBeInTheDocument()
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

  it('says why it is read-only and what the summary is from icons beside the titles', async () => {
    setup()
    const lock = within(await screen.findByRole('heading', { level: 1 })).getByRole('button', { name: '唯讀' })
    expect(screen.queryByText(/教師不能修改或回覆/)).toBeNull()
    await userEvent.click(lock)
    expect(await screen.findByRole('tooltip')).toHaveTextContent('教師不能修改或回覆')
    await userEvent.keyboard('{Escape}')
    await screen.findByText('我傾向拉桿')
    expect(screen.queryByText(/不是成績或正誤評判/)).toBeNull()
    await userEvent.click(screen.getByRole('button', { name: '對話摘要說明' }))
    expect(await screen.findByRole('tooltip')).toHaveTextContent('不是成績或正誤評判')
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
    expect(within(screen.getByRole('list', { name: '對話原文' })).getAllByText('message')).toHaveLength(3)
    await waitFor(() => expect(screen.getAllByText('message')).toHaveLength(6))
    expect(screen.queryByText('我會拉桿。')).not.toBeInTheDocument()
  })

  it('shows the not-found error when the conversation is not available to this teacher', async () => {
    setup(apiError(404, 'not_found'))
    expect(await screen.findByRole('alert')).toHaveTextContent('找不到資料。')
    expect(screen.queryByRole('list', { name: '對話原文' })).not.toBeInTheDocument()
  })
})

describe('Teacher insights', () => {
  it('shows the stance and claim below the transcript, with reasons in a separate card', async () => {
    setup()
    const reasons = await screen.findByRole('region', { name: '思考脈絡' })
    const summary = screen.getByRole('region', { name: '對話摘要' })
    expect(summary).toHaveTextContent('主要立場我傾向拉桿')
    expect(summary).toHaveTextContent('最終主張我仍有保留')
    expect(reasons).toHaveTextContent('核心理由先減少傷亡')
    expect(screen.getByRole('list', { name: '對話原文' }).compareDocumentPosition(summary))
      .toBe(Node.DOCUMENT_POSITION_FOLLOWING)
    expect(screen.queryByText(/目前停在|尚未回答|釐清|論證|挑戰/u)).not.toBeInTheDocument()
  })

  it.each([null, '  '])('omits the final claim when it is %s, even with an empty transcript', async (claim) => {
    setup(transcript({ messages: [] }))
    server.use(http.get(insightsPath, () => HttpResponse.json({ ...insights, claim })))
    expect(await screen.findByText('我傾向拉桿')).toBeVisible()
    expect(screen.getByText('這場對話沒有訊息。')).toBeVisible()
    expect(screen.queryByText('最終主張')).not.toBeInTheDocument()
  })

  it.each([
    ['missing', '這場對話尚無摘要。'],
    ['pending', '正在產生總結…'],
    ['failed', '總結產生失敗。'],
  ])('keeps the original readable for %s summaries', async (status, message) => {
    setup()
    server.use(http.get(insightsPath, () => HttpResponse.json({
      ...insights, status, stance: null, reasons: null, claim: null,
    })))
    expect(await screen.findByText(message)).toBeVisible()
    expect(screen.getByText('我會拉桿。')).toBeVisible()
    expect(screen.queryByText('最終主張')).not.toBeInTheDocument()
  })

  it('loads the summary independently while the transcript is already readable', async () => {
    let release!: () => void
    const response = new Promise<void>((resolve) => { release = resolve })
    setup()
    server.use(http.get(insightsPath, async () => {
      await response
      return HttpResponse.json(insights)
    }))
    try {
      const summary = await screen.findByRole('region', { name: '對話摘要' })
      expect(summary.querySelector('[aria-busy="true"] .vedute-skeleton')).not.toBeNull()
      expect(screen.getByText('我會拉桿。')).toBeVisible()
    } finally {
      release()
    }
    expect(await screen.findByText('我傾向拉桿')).toBeVisible()
  })

  it('retries only insights and preserves the original transcript', async () => {
    let reads = 0
    let retry = false
    setup(() => {
      reads += 1
      return HttpResponse.json(transcript())
    })
    server.use(http.get(insightsPath, () => retry ? HttpResponse.json(insights) : apiError(500, 'internal')))
    const alert = await screen.findByRole('alert')
    expect(screen.getByText('我會拉桿。')).toBeVisible()
    const initialReads = reads
    retry = true
    await userEvent.click(within(alert).getByRole('button', { name: '重試' }))
    expect(await screen.findByText('我傾向拉桿')).toBeVisible()
    expect(reads).toBe(initialReads)
    expect(screen.queryByRole('alert')).not.toBeInTheDocument()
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
    await waitFor(() => expect(container.querySelector('.vedute-skeleton')).not.toBeInTheDocument())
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
    setup(transcript({ messages: [], turn_count: 0 }))
    expect(await screen.findByText('回合：0')).toBeVisible()
    await screen.findByRole('heading', { name: /電車難題/ })
    const page = within(screen.getByRole('main'))
    expect(page.getByRole('button', { name: '唯讀' })).toBeVisible()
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
    server.use(http.get(insightsPath, () => {
      requests += 1
      return HttpResponse.json(insights)
    }))
    expect(await screen.findByRole('heading', { name: '你沒有權限執行這個操作。' })).toBeVisible()
    expect(screen.queryByRole('list', { name: '對話原文' })).not.toBeInTheDocument()
    expect(requests).toBe(0)
  })
})
