import { screen, waitFor } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { http, HttpResponse } from 'msw'
import { afterEach, describe, expect, it, vi } from 'vitest'
import { TopicDimensionsDialog } from './topic-dimensions'
import { apiError, makeMe, mockMe, renderApp } from '@/test/render'
import { server } from '@/test/server'

const topic = { id: 't1', title: 'Water', description: '', is_active: true }
const path = '/api/topics/t1/dimensions'
const ready = () => ({
  scale: 'legacy',
  dimensions: Array.from({ length: 6 }, (_, index) => ({
    id: `d${index + 1}`,
    name: { zh_tw: `維度${index + 1}`, en: `Dimension ${index + 1}`, es: `Dimensión ${index + 1}` },
    description: { zh_tw: '衡量取捨', en: 'Consider tradeoffs', es: 'Considera las alternativas' },
    rubric: ['1', '2', '3', '4', '5'],
  })),
  locked: false, prompt_version: 'topic-dimensions-v1', rubric_language: 'zh-TW', pending_languages: [],
})
const field = (label: string, index: number) => screen.getAllByLabelText(label)[index] as HTMLElement
const firstName = async () => {
  await screen.findAllByLabelText('維度名稱')
  return field('維度名稱', 0)
}
const toast = () => document.querySelector('[role="dialog"] .vedute-toast')
const savedToast = () => waitFor(() => expect(toast()).toHaveTextContent('已儲存維度。'))
const render = () => {
  mockMe(makeMe({ teacher: true }))
  return renderApp(<TopicDimensionsDialog topic={topic} close={() => {}} />)
}

afterEach(() => vi.restoreAllMocks())

describe('topic dimension editing', () => {
  it('uses the saved server values for the next edit without losing the saved notice', async () => {
    const view = ready()
    const submissions: unknown[] = []
    server.use(
      http.get(path, () => HttpResponse.json(view)),
      http.patch(path, async ({ request }) => {
        submissions.push(await request.json())
        view.dimensions[0]!.name.zh_tw = '維度1！'
        return HttpResponse.json(view)
      }),
    )
    render()
    const name = await firstName()
    await userEvent.clear(name)
    await userEvent.type(name, '  維度1！  ')
    await userEvent.click(screen.getByRole('button', { name: '儲存' }))
    await savedToast()
    expect(field('維度名稱', 0)).toHaveValue('維度1！')
    expect(screen.getByRole('button', { name: '儲存' })).toBeDisabled()
    await userEvent.type(field('給學生的說明', 0), '。')
    await userEvent.click(screen.getByRole('button', { name: '儲存' }))
    await waitFor(() => expect(submissions).toHaveLength(2))
    expect(submissions[1]).toMatchObject({ dimensions: [{ id: 'd1', name: '維度1！' }, {}, {}, {}, {}, {}] })
  })

  it('enables save only while a dimension differs from what is stored', async () => {
    server.use(http.get(path, () => HttpResponse.json(ready())))
    render()
    const name = await firstName()
    const save = screen.getByRole('button', { name: '儲存' })
    expect(save).toBeDisabled()
    await userEvent.type(name, '！')
    expect(save).toBeEnabled()
    await userEvent.type(name, '{Backspace}')
    expect(save).toBeDisabled()
  })

  it('preserves drafts after a save error and permits retry', async () => {
    // 測試環境不播動畫，舊通知的離場不會結束；改用減少動態，直接換成新的通知
    vi.spyOn(window, 'matchMedia').mockImplementation((query) => Object.assign(new EventTarget(), {
      matches: query.includes('prefers-reduced-motion'), media: query, onchange: null, addListener() {}, removeListener() {},
    }) as MediaQueryList)
    server.use(
      http.get(path, () => HttpResponse.json(ready())),
      http.patch(path, () => apiError(500, 'internal')),
    )
    render()
    const name = await firstName()
    await userEvent.clear(name)
    await userEvent.type(name, '珍惜資源')
    await userEvent.click(screen.getByRole('button', { name: '儲存' }))
    await waitFor(() => expect(toast()).toHaveTextContent('系統發生錯誤'))
    expect(screen.getByRole('alert')).toHaveTextContent('系統發生錯誤')
    expect(name).toHaveValue('珍惜資源')
    server.use(http.patch(path, () => HttpResponse.json(ready())))
    await userEvent.click(screen.getByRole('button', { name: '儲存' }))
    await savedToast()
  })

  it('reloads the permanent lock if a conversation starts during editing', async () => {
    let view = ready()
    server.use(
      http.get(path, () => HttpResponse.json(view)),
      http.patch(path, () => {
        view = { ...view, locked: true }
        return apiError(409, 'dimensions_locked')
      }),
    )
    render()
    await userEvent.type(await firstName(), '！')
    await userEvent.click(screen.getByRole('button', { name: '儲存' }))
    await waitFor(() => expect(toast()).toHaveTextContent('已有對話，評分準則已鎖定。'))
    expect(await screen.findByText('已有對話，評分準則已鎖定。', { selector: '.type-note span' })).toBeInTheDocument()
    expect(screen.getByRole('alert')).toHaveTextContent('已有對話，評分準則已鎖定。')
    expect(field('維度名稱', 0)).not.toHaveAttribute('readonly')
    const rubrics = screen.getAllByRole('textbox', { hidden: true })
      .filter((input) => input.id.startsWith('dimension-rubric-'))
    expect(rubrics).toHaveLength(30)
    for (const input of rubrics) expect(input).toHaveAttribute('readonly')
  })

  it('keeps edited names when a conversation locks the rubric during editing', async () => {
    let view = ready()
    server.use(
      http.get(path, () => HttpResponse.json(view)),
      http.patch(path, () => {
        view = { ...view, locked: true }
        return apiError(409, 'dimensions_locked')
      }),
    )
    render()
    const name = await firstName()
    await userEvent.clear(name)
    await userEvent.type(name, '珍惜資源')
    const rubric = document.getElementById('dimension-rubric-d1-0') as HTMLTextAreaElement
    await userEvent.type(rubric, '改過的準則')
    await userEvent.click(screen.getByRole('button', { name: '儲存' }))
    await waitFor(() => expect(toast()).toHaveTextContent('已有對話，評分準則已鎖定。'))
    expect(await screen.findByText('已有對話，評分準則已鎖定。', { selector: '.type-note span' })).toBeInTheDocument()
    expect(screen.getByRole('alert')).toHaveTextContent('已有對話，評分準則已鎖定。')
    expect(field('維度名稱', 0)).toHaveValue('珍惜資源')
    expect(document.getElementById('dimension-rubric-d1-0')).toHaveValue('1')
  })

  it('locks the fields while saving and confirms a save that completes a pending language', async () => {
    let finish = () => {}
    const saving = new Promise<void>((resolve) => { finish = resolve })
    server.use(
      http.get(path, () => HttpResponse.json({ ...ready(), pending_languages: ['zh-TW'] })),
      http.patch(path, async () => {
        await saving
        return HttpResponse.json(ready())
      }),
    )
    render()
    const name = await firstName()
    await userEvent.type(name, '！')
    await userEvent.click(screen.getByRole('button', { name: '儲存' }))
    expect(name).toBeDisabled()
    finish()
    await savedToast()
    expect(field('維度名稱', 0)).toHaveValue('維度1')
  })

  it('keeps an unsaved edit when a missing translation arrives', async () => {
    let view: Omit<ReturnType<typeof ready>, 'pending_languages'> & { pending_languages: string[] } =
      { ...ready(), pending_languages: ['zh-TW'] }
    server.use(
      http.get(path, () => HttpResponse.json(view)),
      http.post(`${path}/retry`, () => HttpResponse.json({ job_id: 'j1', status: 'pending' }, { status: 202 })),
      http.get('/api/ai-jobs/j1', () => {
        view = ready()
        view.dimensions[1]!.name.zh_tw = '補好的名稱'
        return HttpResponse.json({ id: 'j1', kind: 'topic_dimensions', status: 'ready', scope: { topic_id: 't1' },
          label_key: 'jobs.topic_dimensions', started_at: '2026-12-30T00:00:00Z', retryable: false })
      }),
    )
    render()
    const name = await firstName()
    await userEvent.clear(name)
    await userEvent.type(name, '珍惜資源')
    await userEvent.click(screen.getByRole('button', { name: '重新翻譯' }))
    await waitFor(() => expect(field('維度名稱', 1)).toHaveValue('補好的名稱'))
    expect(field('維度名稱', 0)).toHaveValue('珍惜資源')
  })
})
