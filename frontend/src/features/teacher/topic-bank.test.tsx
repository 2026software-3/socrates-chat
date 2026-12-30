import { screen, waitFor, within } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { http, HttpResponse } from 'msw'
import { describe, expect, it } from 'vitest'
import { TopicsPage } from '@/features/admin/topics-page'
import { renderTeacherPage } from '@/features/teacher/test-helpers'
import type { Topic } from '@/lib/types'
import { apiError } from '@/test/render'
import { server } from '@/test/server'

const trolley: Topic = {
  id: 't1',
  title: '電車難題',
  description: '你會拉桿嗎？',
  is_active: true,
  title_pending: false,
  pending_questions: [],
}

async function selectLanguage(dialog: HTMLElement, name: string) {
  within(dialog).getByRole('combobox', { name: '編輯語言' }).focus()
  await userEvent.keyboard('{ArrowDown}')
  await userEvent.click(await screen.findByRole('option', { name }))
}

describe('teacher topic bank', () => {
  it('lets a teacher see the built-in trolley problem and add a topic through /api/topics', async () => {
    const topics = [trolley]
    let body: unknown
    server.use(
      http.get('/api/topics', () => HttpResponse.json(topics)),
      http.post('/api/topics', async ({ request }) => {
        body = await request.json()
        const created = { ...trolley, id: 't2', title: (body as { title: string }).title }
        topics.push(created)
        return HttpResponse.json(created, { status: 201 })
      }),
    )
    renderTeacherPage(<TopicsPage />)
    expect(await screen.findByText('電車難題')).toBeInTheDocument()
    await userEvent.click(screen.getByRole('button', { name: '+ 新增題目' }))
    const dialog = await screen.findByRole('dialog', { name: '新增題目' })
    await userEvent.type(within(dialog).getByLabelText('題目名稱'), '說謊可以嗎')
    await userEvent.click(within(dialog).getByRole('button', { name: '新增題目' }))
    expect(await screen.findByText('說謊可以嗎')).toBeInTheDocument()
    expect(body).toEqual({ title: '說謊可以嗎' })
  })

  it('toggles a topic through the teacher endpoint', async () => {
    let url = ''
    server.use(
      http.get('/api/topics', () => HttpResponse.json([trolley])),
      http.patch('/api/topics/:id', async ({ request }) => {
        url = new URL(request.url).pathname
        return HttpResponse.json({ ...trolley, ...((await request.json()) as object) })
      }),
    )
    renderTeacherPage(<TopicsPage />)
    await userEvent.click(await screen.findByRole('button', { name: '停用「電車難題」' }))
    await userEvent.click(within(await screen.findByRole('alertdialog')).getByRole('button', { name: '停用題目' }))
    await screen.findByText('已停用')
    expect(url).toBe('/api/topics/t1')
  })

  it('retries pending dimensions and edits one language on a locked topic', async () => {
    const empty = { scale: 'legacy', dimensions: null, locked: false, prompt_version: null, pending_languages: [] }
    const dimension = {
      id: 'd1',
      name: { zh_tw: '謹慎', en: 'Caution', es: 'Cautela' },
      description: { zh_tw: '先衡量風險', en: 'Consider risks', es: 'Considera los riesgos' },
      rubric: ['一', '二', '三', '四', '五'],
    }
    const ready = {
      scale: 'legacy',
      dimensions: Array.from({ length: 6 }, (_, index) => ({ ...dimension, id: `d${index + 1}` })),
      locked: true, prompt_version: 'topic-dimensions-v1', pending_languages: [],
    }
    let submitted: unknown
    let generated = false
    server.use(
      http.get('/api/topics', () => HttpResponse.json([trolley])),
      http.get('/api/topics/t1/dimensions', () => HttpResponse.json(generated ? ready : empty)),
      http.post('/api/topics/t1/dimensions/retry', () => {
        generated = true
        return HttpResponse.json({ job_id: 'jd', status: 'pending' }, { status: 202 })
      }),
      http.get('/api/ai-jobs/jd', () => HttpResponse.json({ id: 'jd', kind: 'topic_dimensions', status: 'ready', label_key: 'jobs.topic_dimensions', scope: { topic_id: 't1' }, started_at: '2026-01-01T00:00:00Z', finished_at: '2026-01-01T00:00:01Z', retryable: false })),
      http.patch('/api/topics/t1/dimensions', async ({ request }) => {
        submitted = await request.json()
        return HttpResponse.json(ready)
      }),
    )
    renderTeacherPage(<TopicsPage />)
    const user = userEvent.setup()
    await user.click(await screen.findByRole('button', { name: /更多操作/ }))
    await user.click(await screen.findByRole('menuitem', { name: '雷達維度' }))
    const dialog = await screen.findByRole('dialog')
    expect(await within(dialog).findByText('維度尚未完成。題目仍可用於對話。')).toBeInTheDocument()
    await user.click(within(dialog).getByRole('button', { name: '重新產生維度' }))
    expect(await within(dialog).findByText('已有對話，評分準則已鎖定。')).toBeInTheDocument()
    await selectLanguage(dialog, 'English')
    const name = within(dialog).getAllByLabelText('維度名稱')[0]!
    expect(name).toHaveValue('Caution')
    await user.clear(name)
    await user.type(name, 'Careful judgment')
    await user.click(within(dialog).getByRole('button', { name: '儲存' }))
    await waitFor(() => expect(dialog.querySelector('.vedute-toast')).toHaveTextContent('已儲存維度。'))
    expect(submitted).toEqual({
      language: 'en',
      dimensions: ready.dimensions.map(({ id, name, description }) => ({
        id, name: id === 'd1' ? 'Careful judgment' : name.en, description: description.en,
      })),
    })
  })

  // staging 2026-12-08：產生時西文翻譯失敗後一直停在待完成，西文欄位是中文，介面上沒有補翻的方法
  it('retries a pending translation from the language that is still waiting', async () => {
    const dimension = {
      id: 'd1',
      name: { zh_tw: '謹慎', en: 'Caution', es: '謹慎' },
      description: { zh_tw: '先衡量風險', en: 'Consider risks', es: '先衡量風險' },
      rubric: ['一', '二', '三', '四', '五'],
    }
    const view = (es: boolean) => ({
      scale: 'stance',
      dimensions: Array.from({ length: 6 }, (_, index) => ({
        ...dimension,
        id: `d${index + 1}`,
        ...(es ? { name: { ...dimension.name, es: 'Cautela' } } : {}),
      })),
      locked: false, prompt_version: 'topic-stance-dimensions-v2', rubric_language: 'zh-TW',
      pending_languages: es ? [] : ['es'],
    })
    let translated = false
    let retries = 0
    server.use(
      http.get('/api/topics', () => HttpResponse.json([trolley])),
      http.get('/api/topics/t1/dimensions', () => HttpResponse.json(view(translated))),
      http.post('/api/topics/t1/dimensions/retry', () => {
        retries += 1
        translated = true
        return HttpResponse.json({ job_id: 'jt', status: 'pending' }, { status: 202 })
      }),
      http.get('/api/ai-jobs/jt', () => HttpResponse.json({ id: 'jt', kind: 'topic_dimensions', status: 'ready', label_key: 'jobs.topic_dimensions', scope: { topic_id: 't1' }, started_at: '2026-01-01T00:00:00Z', finished_at: '2026-01-01T00:00:01Z', retryable: false })),
    )
    renderTeacherPage(<TopicsPage />)
    const user = userEvent.setup()
    await user.click(await screen.findByRole('button', { name: /更多操作/ }))
    await user.click(await screen.findByRole('menuitem', { name: '雷達維度' }))
    const dialog = await screen.findByRole('dialog')
    await within(dialog).findAllByLabelText('維度名稱')
    expect(within(dialog).queryByRole('button', { name: '重新翻譯' })).not.toBeInTheDocument()
    await selectLanguage(dialog, 'Español')
    expect(within(dialog).getByText('此語言的翻譯尚待完成，目前顯示原文。')).toBeInTheDocument()
    await user.click(within(dialog).getByRole('button', { name: '重新翻譯' }))
    expect(await within(dialog).findAllByDisplayValue('Cautela')).toHaveLength(6)
    expect(within(dialog).queryByText('此語言的翻譯尚待完成，目前顯示原文。')).not.toBeInTheDocument()
    expect(retries).toBe(1)
  })

  it('edits the rubric only in the language it was written in', async () => {
    const dimension = {
      id: 'd1',
      name: { zh_tw: '謹慎', en: 'Caution', es: 'Cautela' },
      description: { zh_tw: '先衡量風險', en: 'Consider risks', es: 'Considera los riesgos' },
      rubric: ['一', '二', '三', '四', '五'],
    }
    const view = {
      scale: 'legacy',
      dimensions: Array.from({ length: 6 }, (_, index) => ({ ...dimension, id: `d${index + 1}` })),
      locked: false, prompt_version: 'topic-dimensions-v1', rubric_language: 'zh-TW', pending_languages: [],
    }
    const submitted: { language: string; dimensions: { rubric?: string[] }[] }[] = []
    server.use(
      http.get('/api/topics', () => HttpResponse.json([trolley])),
      http.get('/api/topics/t1/dimensions', () => HttpResponse.json(view)),
      http.patch('/api/topics/t1/dimensions', async ({ request }) => {
        submitted.push((await request.json()) as (typeof submitted)[number])
        return HttpResponse.json(view)
      }),
    )
    renderTeacherPage(<TopicsPage />)
    const user = userEvent.setup()
    await user.click(await screen.findByRole('button', { name: /更多操作/ }))
    await user.click(await screen.findByRole('menuitem', { name: '雷達維度' }))
    const dialog = await screen.findByRole('dialog')
    await within(dialog).findByLabelText('編輯語言')
    expect(within(dialog).getAllByLabelText('1 分')[0]).not.toHaveAttribute('readonly')
    await user.type(within(dialog).getAllByLabelText('維度名稱')[0]!, '！')
    await user.click(within(dialog).getByRole('button', { name: '儲存' }))
    await waitFor(() => expect(submitted).toHaveLength(1))
    await selectLanguage(dialog, 'English')
    expect(within(dialog).getAllByLabelText('1 分')[0]).toHaveAttribute('readonly')
    await user.type(within(dialog).getAllByLabelText('維度名稱')[0]!, '!')
    await user.click(within(dialog).getByRole('button', { name: '儲存' }))
    await waitFor(() => expect(submitted).toHaveLength(2))
    expect(submitted.map((body) => body.dimensions[0]!.rubric)).toEqual([dimension.rubric, undefined])
  })

  it('shows a recoverable error when dimension loading fails', async () => {
    let attempts = 0
    server.use(
      http.get('/api/topics', () => HttpResponse.json([trolley])),
      http.get('/api/topics/t1/dimensions', () => {
        attempts += 1
        return attempts === 1
          ? apiError(500, 'internal')
          : HttpResponse.json({ scale: 'legacy', dimensions: null, locked: false, pending_languages: [] })
      }),
    )
    renderTeacherPage(<TopicsPage />)
    await userEvent.click(await screen.findByRole('button', { name: /更多操作/ }))
    await userEvent.click(await screen.findByRole('menuitem', { name: '雷達維度' }))
    const dialog = await screen.findByRole('dialog')
    await userEvent.click(await within(dialog).findByRole('button', { name: '重試' }))
    expect(await within(dialog).findByText('維度尚未完成。題目仍可用於對話。')).toBeInTheDocument()
  })
})

it('labels new topic rubric entries from -2 to 2 instead of 1 to 5', async () => {
  const dimension = {
    id: 'd1', name: { zh_tw: '公開理由', en: 'Public reasons', es: 'Razones públicas' },
    description: { zh_tw: '是否贊成公開理由', en: 'Whether reasons should be public', es: 'Si las razones deben ser públicas' },
    rubric: ['強烈反對', '稍微反對', '無感', '稍微贊成', '強烈贊成'],
  }
  server.use(
    http.get('/api/topics', () => HttpResponse.json([trolley])),
    http.get('/api/topics/t1/dimensions', () => HttpResponse.json({
      scale: 'stance', dimensions: Array.from({ length: 6 }, (_, i) => ({ ...dimension, id: `d${i + 1}` })),
      locked: false, rubric_language: 'zh-TW', prompt_version: 'topic-stance-dimensions-v1', pending_languages: [],
    })),
  )
  renderTeacherPage(<TopicsPage />)
  await userEvent.click(await screen.findByRole('button', { name: /更多操作/ }))
  await userEvent.click(await screen.findByRole('menuitem', { name: '雷達維度' }))
  const dialog = await screen.findByRole('dialog')
  expect(await within(dialog).findAllByLabelText('-2 分')).toHaveLength(6)
  expect(within(dialog).getAllByLabelText('0 分')).toHaveLength(6)
  expect(within(dialog).queryByLabelText('5 分')).not.toBeInTheDocument()
})