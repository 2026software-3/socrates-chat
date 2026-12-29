import { sites } from '@/components/vedute/entry/plan'
import { readFileSync } from 'node:fs'
import path from 'node:path'
import { act, fireEvent, render, screen, waitFor, within } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { http, HttpResponse } from 'msw'
import { MemoryRouter } from 'react-router'
import { toast } from 'sonner'
import { afterEach, describe, expect, it, vi } from 'vitest'
import { I18nProvider } from '@/i18n'
import { PlateCard } from '@/components/vedute/plate-card'
import { makeMe, mockMe, renderApp } from '@/test/render'
import { server } from '@/test/server'
import {
  AREAS_BY_ROLE,
  LegendList,
  BackHeader,
  CarvedInscription,
  Colophon,
  AgoraPlan,
  PageHeader,
  PageTitle,
  PlanSheet,
  Sidebar,
  TabBar,
  Topbar,
  resolveAreaSubTabs,
  resolveCurrentArea,
  resolveFocusConfig,
  resolveShellRole,
} from './index'

function mockViewport(initialWidth: number, reducedMotion = false) {
  let width = initialWidth
  const entries = new Map<string, { mql: MediaQueryList; listeners: Set<() => void> }>()
  const evaluate = (query: string) => {
    if (query.includes('prefers-reduced-motion')) return reducedMotion
    const min = query.match(/min-width:\s*(\d+)px/)
    const max = query.match(/max-width:\s*(\d+)px/)
    if (min && width < Number(min[1])) return false
    if (max && width > Number(max[1])) return false
    return true
  }
  const matchMedia = vi.fn((query: string): MediaQueryList => {
    const existing = entries.get(query)
    if (existing) return existing.mql
    const listeners = new Set<() => void>()
    const mql: MediaQueryList = {
      get matches() {
        return evaluate(query)
      },
      media: query,
      onchange: null,
      addEventListener: (_: string, cb: EventListenerOrEventListenerObject) => {
        if (typeof cb === 'function') listeners.add(cb as () => void)
      },
      removeEventListener: (_: string, cb: EventListenerOrEventListenerObject) => {
        if (typeof cb === 'function') listeners.delete(cb as () => void)
      },
      addListener: () => {},
      removeListener: () => {},
      dispatchEvent: () => false,
    }
    entries.set(query, { mql, listeners })
    return mql
  })
  vi.stubGlobal('matchMedia', matchMedia)
  return {
    resize(nextWidth: number) {
      width = nextWidth
      act(() => {
        for (const { listeners } of entries.values()) {
          for (const cb of listeners) cb()
        }
      })
    },
  }
}

afterEach(() => {
  vi.unstubAllGlobals()
})

describe('shell area definitions and route resolution', () => {
  it('defines exact Greek-numbered legend items per role matching DESIGN.md', () => {
    expect(AREAS_BY_ROLE.student.map((a) => [a.numeral, a.building, a.to])).toEqual([
      ['Α', 'south', '/'],
      ['Β', 'tholos', '/practice'],
      ['Γ', 'zeus', '/conversations'],
      ['Δ', 'heroes', '/tasks'],
      ['Ε', 'hephaistos', '/companion'],
      ['ΣΤ', 'metroon', '/account'],
    ])
    expect(AREAS_BY_ROLE.teacher.map((a) => [a.numeral, a.building, a.to])).toEqual([
      ['Α', 'south', '/teacher/classrooms'],
      ['Β', 'metroon', '/teacher/topics'],
      ['Γ', 'heroes', '/teacher/books'],
      ['Δ', 'basileios', '/teacher/roster'],
      ['Ε', 'zeus', '/teacher/summaries'],
    ])
    expect(AREAS_BY_ROLE.admin.map((a) => [a.numeral, a.building, a.to])).toEqual([
      ['Α', 'basileios', '/admin'],
      ['Β', 'south', '/admin/classrooms'],
      ['Γ', 'hephaistos', '/admin/teachers'],
      ['Δ', 'heroes', '/admin/books'],
      ['Ε', 'metroon', '/admin/topics'],
      ['ΣΤ', 'tholos', '/admin/system-ai'],
      ['Ζ', 'zeus', '/admin/diagnostics'],
    ])
  })

  it('resolves role by current path for multi-role accounts', () => {
    const both = { student: false, teacher: true, admin: true }
    expect(resolveShellRole('/admin/teachers', both)).toBe('admin')
    expect(resolveShellRole('/teacher/classrooms', both)).toBe('teacher')
    expect(resolveShellRole('/account', both)).toBe('teacher')

    const all = { student: true, teacher: true, admin: true }
    expect(resolveShellRole('/', all)).toBe('student')
    expect(resolveShellRole('/teacher/topics', all)).toBe('teacher')
    expect(resolveShellRole('/admin/diagnostics', all)).toBe('admin')
  })

  it('resolves current area including grouped sub-pages and #practice anchor', () => {
    expect(resolveCurrentArea('student', '/', '')?.id).toBe('classrooms')
    expect(resolveCurrentArea('student', '/', '#practice')?.id).toBe('practice')
    expect(resolveCurrentArea('student', '/practice', '')?.id).toBe('practice')
    expect(resolveCurrentArea('student', '/practice/t1', '')?.id).toBe('practice')
    expect(resolveCurrentArea('student', '/conversations', '')?.id).toBe('conversations')
    expect(resolveCurrentArea('student', '/tasks', '')?.id).toBe('tasks')
    expect(resolveCurrentArea('student', '/parts', '')?.id).toBe('companion')
    expect(resolveCurrentArea('student', '/account', '')?.id).toBe('profile')

    expect(resolveCurrentArea('teacher', '/teacher/keys', '')?.id).toBe('classrooms')
    expect(resolveCurrentArea('admin', '/admin/admins', '')?.id).toBe('teachers')
    expect(resolveCurrentArea('admin', '/admin/teachers/keys', '')?.id).toBe('teachers')
    expect(resolveCurrentArea('admin', '/admin/announcements', '')?.id).toBe('settings')
    expect(resolveCurrentArea('admin', '/admin/tasks', '')?.id).toBe('settings')
    expect(resolveCurrentArea('admin', '/admin/parts', '')?.id).toBe('settings')
    expect(resolveCurrentArea('admin', '/admin/services', '')?.id).toBe('logs')
    expect(resolveCurrentArea('admin', '/admin/metrics', '')?.id).toBe('logs')
    expect(resolveCurrentArea('admin', '/admin/diagnostics/fingerprints', '')?.id).toBe('logs')
    expect(resolveCurrentArea('admin', '/admin/traces', '')?.id).toBe('logs')
    expect(resolveCurrentArea('admin', '/admin/traces/4bf92f3577b34da6a3ce929d0e0e4736', '')?.id).toBe('logs')
    expect(resolveCurrentArea('admin', '/admin/ai-jobs', '')?.id).toBe('logs')
    expect(resolveCurrentArea('admin', '/admin/audit-logs', '')?.id).toBe('logs')
    expect(resolveCurrentArea('admin', '/admin/complaints', '')?.id).toBe('logs')
    expect(resolveAreaSubTabs(resolveCurrentArea('teacher', '/teacher/classrooms/r1', ''), '/teacher/classrooms/r1')).toBeUndefined()
    expect(resolveAreaSubTabs(resolveCurrentArea('admin', '/admin/traces/abc', ''), '/admin/traces/abc')).toBeDefined()
    expect(resolveAreaSubTabs(resolveCurrentArea('admin', '/admin/diagnostics/fingerprints', ''), '/admin/diagnostics/fingerprints')).toBeDefined()
  })

  it('identifies focus routes (conversation, transcript, student summary)', () => {
    expect(resolveFocusConfig('/conversations/c1', 'student')).toMatchObject({
      backTo: '/conversations',
      numeral: 'Γ',
      building: 'zeus',
    })
    expect(resolveFocusConfig('/conversations/c1/argument-tree', 'student')).toMatchObject({
      backTo: '/conversations/c1#summary',
      numeral: 'Γ',
      building: 'zeus',
    })
    expect(resolveFocusConfig('/teacher/classrooms/r1/conversations/c1', 'teacher')).toMatchObject({
      backTo: '/teacher/classrooms/r1',
      numeral: 'Ε',
      building: 'zeus',
    })
    expect(resolveFocusConfig('/admin/classrooms/r1/students/s1', 'admin')).toMatchObject({
      backTo: '/admin/classrooms/r1/students',
      numeral: 'Ζ',
      building: 'zeus',
    })
    expect(resolveFocusConfig('/conversations', 'student')).toBeNull()
    expect(resolveFocusConfig('/teacher/classrooms/r1', 'teacher')).toBeNull()
  })
})

describe('Vedute shell primitives', () => {
  it('writes building names and area numbers in Greek letters, never in look-alike Latin ones', () => {
    for (const site of Object.values(sites)) expect(site.la).toMatch(/^[Α-Ω ]+$/)
    for (const area of Object.values(AREAS_BY_ROLE).flat()) expect(area.numeral).toMatch(/^[Α-Ω]+$/)
  })

  it.each(['zh-TW', 'en', 'es'] as const)('never lets a screen reader read the Greek decoration (%s)', (lang) => {
    const areas = AREAS_BY_ROLE.student
    const props = { role: 'student', areas, currentArea: areas[5] } as const
    render(
      <I18nProvider initial={lang}>
        <MemoryRouter>
          <Topbar me={makeMe()} role="student" area={areas[5]} drawerOpen={false} sheetOpen onOpenDrawer={vi.fn()} onOpenSheet={vi.fn()} />
          <Sidebar {...props} />
          <PlanSheet {...props} open onClose={vi.fn()} />
          <TabBar {...props} sheetOpen={false} onOpenSheet={vi.fn()} />
          <BackHeader backTo="/" backLabel="Back" title="Title" numeral="Γ" inscription="ΣΤΟΑ ΤΟΥ ΔΙΟΣ" detail="Detail" />
          <PageHeader area={areas[5]} title="Title" />
          <PageTitle title="Title" inscription="ΜΗΤΡΩΟΝ" />
          <PlateCard numeral={1} title="Title" action={null} />
          <Colophon />
        </MemoryRouter>
      </I18nProvider>,
    )
    const spoken = document.body.cloneNode(true) as HTMLElement
    for (const hidden of spoken.querySelectorAll('[aria-hidden="true"]')) hidden.remove()
    expect(spoken.textContent.match(/[\u0370-\u03ff]+/g)).toBeNull()
    for (const el of spoken.querySelectorAll('[aria-label]')) expect(el.getAttribute('aria-label')).not.toMatch(/[\u0370-\u03ff]/)
  })

  it.each(['student', 'teacher', 'admin'] as const)('ends the %s sidebar with the usage meter, not a footnote', (role) => {
    render(
      <I18nProvider initial="zh-TW">
        <MemoryRouter>
          <Sidebar areas={AREAS_BY_ROLE[role]} footerExtra={<p data-testid="usage">AI 用量</p>} />
        </MemoryRouter>
      </I18nProvider>,
    )
    expect(document.querySelector('[data-vedute-sidebar]')?.lastElementChild).toBe(screen.getByTestId('usage'))
  })

  it('tells screen readers the current area by name in the sidebar and the plan sheet', () => {
    const areas = AREAS_BY_ROLE.student
    const props = { role: 'student', areas, currentArea: areas[5] } as const
    render(
      <I18nProvider initial="zh-TW">
        <MemoryRouter>
          <Sidebar {...props} />
          <PlanSheet {...props} open onClose={vi.fn()} />
        </MemoryRouter>
      </I18nProvider>,
    )
    expect(screen.getAllByText('你在個人檔案')).toHaveLength(2)
    expect(screen.getByText('你在 ΣΤ')).toHaveAttribute('aria-hidden', 'true')
  })

  it.each([
    ['zh-TW', '南柱廊'],
    ['en', 'South Stoa'],
    ['es', 'Estoa Sur'],
  ] as const)('names the buildings in the legend in the reader’s language (%s)', (lang, name) => {
    render(
      <I18nProvider initial={lang}>
        <MemoryRouter>
          <LegendList areas={AREAS_BY_ROLE.student} />
        </MemoryRouter>
      </I18nProvider>,
    )
    expect(screen.getByText(name)).toBeInTheDocument()
  })

  it('carves the Greek inscription with interpuncts and per-glyph stagger indices', () => {
    const { container } = render(<CarvedInscription text="ΝΟΤΙΑ ΣΤΟΑ" delayMs={380} animateKey="south" />)
    const root = container.querySelector('[data-vedute-inscription]')
    expect(root).toHaveAttribute('aria-hidden', 'true')
    expect(root?.getAttribute('style')).toContain('--chisel-delay: 380ms')
    expect(root?.textContent).toBe('ΝΟΤΙΑ·ΣΤΟΑ')
    const glyphs = root?.querySelectorAll('[data-glyph]')
    expect(glyphs?.length).toBe('ΝΟΤΙΑ·ΣΤΟΑ'.length)
  })

  it('opens the current building on the Nolli AgoraPlan and marks SVG aria-hidden', () => {
    const onSelect = vi.fn()
    const { container } = render(
      <AgoraPlan
        areas={AREAS_BY_ROLE.student}
        currentAreaId="conversations"
        onSelectArea={onSelect}
      />,
    )
    const svg = container.querySelector('svg')
    expect(svg).toHaveAttribute('aria-hidden', 'true')
    const zeus = container.querySelector('[data-building="zeus"]')
    expect(zeus).toHaveClass('is-here')
    expect(container.querySelector('[data-building="basileios"]')).toHaveClass('is-inert')
    expect(container.querySelector('[data-vedute-plan-pin]')?.textContent).toBe('Γ')

    fireEvent.click(container.querySelector('[data-building="heroes"]')!)
    expect(onSelect).toHaveBeenCalledWith(expect.objectContaining({ id: 'tasks' }))
  })

  it('renders PageHeader with responsive AVIF/WebP plate, area wash, fade, numeral pin, and carved Greek', () => {
    const { container } = render(
      <I18nProvider initial="zh-TW">
        <MemoryRouter>
          <PageHeader
            title="我的教室"
            subtitle="本週有 2 個討論活動"
            area={AREAS_BY_ROLE.student[0]}
          />
        </MemoryRouter>
      </I18nProvider>,
    )
    expect(screen.getByRole('heading', { level: 1, name: '我的教室' })).toBeInTheDocument()
    const avif = container.querySelector('picture source[type="image/avif"]')
    const webp = container.querySelector('picture source[type="image/webp"]')
    expect(avif).not.toBeNull()
    expect(webp).not.toBeNull()
    expect(avif?.getAttribute('srcset')).toContain('south-sm')
    expect(avif).toHaveAttribute('media', '(max-width: 767px)')
    expect(container.querySelector('img')?.getAttribute('src')).toContain('south-lg')
    expect(container.querySelector('[data-vedute-wash="aerugo"]')).not.toBeNull()
    expect(container.querySelector('.vedute-page-header-fade')).not.toBeNull()
    expect(container.querySelector('[data-vedute-header-pin]')?.textContent).toBe('Α')
  })

  it('renders PageTitle with optional eyebrow, inscription, and note', () => {
    render(<PageTitle eyebrow="教室名稱" title="哲學概論" inscription="ΝΟΤΙΑ·ΣΤΟΑ" note="唯讀" />)
    expect(screen.getByRole('heading', { level: 1, name: '哲學概論' })).toBeInTheDocument()
    expect(screen.getByText('教室名稱')).toBeInTheDocument()
    expect(screen.getByText('ΝΟΤΙΑ·ΣΤΟΑ')).toBeInTheDocument()
    expect(screen.getByText('唯讀')).toBeInTheDocument()
  })

  it('renders BackHeader with back link, title, and carved location', () => {
    render(
      <I18nProvider initial="zh-TW">
        <MemoryRouter>
          <BackHeader
            backTo="/conversations"
            backLabel="返回我的對話"
            title="民主一定比較公平嗎？"
            numeral="Γ"
            inscription="ΣΤΟΑ ΤΟΥ ΔΙΟΣ"
            detail="宙斯柱廊・第 5 輪"
          />
        </MemoryRouter>
      </I18nProvider>,
    )
    expect(screen.getByRole('link', { name: /返回我的對話/ })).toHaveAttribute('href', '/conversations')
    expect(screen.getByText('民主一定比較公平嗎？')).toBeInTheDocument()
    expect(screen.getByText('宙斯柱廊・第 5 輪')).toBeInTheDocument()
  })

  it('renders Colophon with a coming-soon privacy note, and the guide and report link only when offered', async () => {
    const infoSpy = vi.spyOn(toast, 'info')
    const openGuide = vi.fn()
    const { rerender } = render(
      <I18nProvider initial="zh-TW">
        <MemoryRouter>
          <Colophon showReportLink />
        </MemoryRouter>
      </I18nProvider>,
    )
    expect(screen.getByRole('contentinfo')).toBeInTheDocument()
    expect(screen.getByText('ΣΩΚΡΑΤΟΥΣ ΔΙΑΤΡΙΒΗ · 2026')).toBeInTheDocument()
    expect(screen.getByRole('link', { name: '回報問題' })).toHaveAttribute('href', '/complaint')
    expect(screen.queryByRole('button', { name: '使用說明' })).not.toBeInTheDocument()
    await userEvent.click(screen.getByRole('button', { name: '紀錄與隱私' }))
    expect(infoSpy).toHaveBeenCalledWith('你發現了神秘頁面，敬請期待。')
    expect(infoSpy).toHaveBeenCalledTimes(1)
    infoSpy.mockRestore()

    rerender(
      <I18nProvider initial="zh-TW">
        <MemoryRouter>
          <Colophon showReportLink={false} onOpenGuide={openGuide} />
        </MemoryRouter>
      </I18nProvider>,
    )
    expect(screen.queryByRole('link', { name: '回報問題' })).not.toBeInTheDocument()
    await userEvent.click(screen.getByRole('button', { name: '使用說明' }))
    expect(openGuide).toHaveBeenCalledOnce()
  })
})

describe('drawer, plan sheet, focus management, and reduced motion', () => {
  it('renders TabBar with 3 frequent areas + Plaza, highlighting Plaza when on a non-frequent area', async () => {
    const user = userEvent.setup()
    const onOpenSheet = vi.fn()
    render(
      <I18nProvider initial="zh-TW">
        <MemoryRouter initialEntries={['/tasks']}>
          <TabBar
            role="student"
            areas={AREAS_BY_ROLE.student}
            currentArea={AREAS_BY_ROLE.student[3]}
            sheetOpen={false}
            onOpenSheet={onOpenSheet}
          />
        </MemoryRouter>
      </I18nProvider>,
    )
    const nav = screen.getByRole('navigation', { name: '主要區域' })
    expect(within(nav).getAllByRole('link')).toHaveLength(3)
    const plaza = within(nav).getByRole('button', { name: '點數' })
    expect(plaza).toHaveTextContent('Δ・點數')
    expect(plaza).toHaveAttribute('aria-current', 'page')
    await user.click(plaza)
    expect(onOpenSheet).toHaveBeenCalledTimes(1)
  })

  it('traps focus in tablet drawer and returns focus to the menu trigger on Escape', async () => {
    mockViewport(768)
    mockMe(makeMe({ student: true }))
    server.use(
      http.get('/api/catalog', () => HttpResponse.json({ activities: [], topics: [] })),
      http.get('/api/points', () => HttpResponse.json({ balance: 128 })),
    )
    renderApp(null, { route: '/' })
    const menuBtn = await screen.findByRole('button', { name: '開啟導覽' })
    await userEvent.click(menuBtn)

    const dialog = await screen.findByRole('dialog', { name: '主導覽' })
    expect(dialog).toHaveAttribute('aria-modal', 'true')
    await waitFor(() => expect(dialog.contains(document.activeElement)).toBe(true))

    await userEvent.keyboard('{Escape}')
    await waitFor(() => expect(screen.queryByRole('dialog', { name: '主導覽' })).not.toBeInTheDocument())
    expect(menuBtn).toHaveFocus()
  })

  it('opens PlanSheet on mobile, traps focus, and returns focus to trigger on Escape', async () => {
    mockViewport(375)
    mockMe(makeMe({ student: true }))
    server.use(
      http.get('/api/catalog', () => HttpResponse.json({ activities: [], topics: [] })),
      http.get('/api/points', () => HttpResponse.json({ balance: 128 })),
    )
    renderApp(null, { route: '/' })
    const tabBar = await screen.findByRole('navigation', { name: '主要區域' })
    const plazaBtn = within(tabBar).getByRole('button', { name: '廣場' })
    await userEvent.click(plazaBtn)

    const sheet = await screen.findByRole('dialog', { name: '廣場平面圖' })
    expect(sheet).toHaveAttribute('aria-modal', 'true')
    await waitFor(() => expect(sheet.contains(document.activeElement)).toBe(true))

    await userEvent.keyboard('{Escape}')
    await waitFor(() => expect(screen.queryByRole('dialog', { name: '廣場平面圖' })).not.toBeInTheDocument())
    expect(plazaBtn).toHaveFocus()
  })

  it('disables animations in shell.css under prefers-reduced-motion: reduce and enables viewport-fit=cover', () => {
    const css = readFileSync(path.resolve(import.meta.dirname, 'shell.css'), 'utf8')
    expect(css).toMatch(/@media\s*\(prefers-reduced-motion:\s*reduce\)/)
    expect(css).toMatch(/animation:\s*none/)
    expect(css).toMatch(/transition:\s*none/)
    const html = readFileSync(path.resolve(import.meta.dirname, '../../../../index.html'), 'utf8')
    expect(html).toContain('viewport-fit=cover')
  })

  it('closes tablet drawer and mobile sheet when crossing breakpoints and does not resurrect them', async () => {
    const vp = mockViewport(768)
    mockMe(makeMe({ student: true }))
    server.use(
      http.get('/api/catalog', () => HttpResponse.json({ activities: [], topics: [] })),
      http.get('/api/points', () => HttpResponse.json({ balance: 128 })),
    )
    renderApp(null, { route: '/' })

    await userEvent.click(await screen.findByRole('button', { name: '開啟導覽' }))
    expect(await screen.findByRole('dialog', { name: '主導覽' })).toBeInTheDocument()

    vp.resize(1024)
    await waitFor(() => expect(screen.queryByRole('dialog', { name: '主導覽' })).not.toBeInTheDocument())
    vp.resize(768)
    expect(screen.queryByRole('dialog', { name: '主導覽' })).not.toBeInTheDocument()

    vp.resize(375)
    const tabBar = screen.getByRole('navigation', { name: '主要區域' })
    await userEvent.click(within(tabBar).getByRole('button', { name: '廣場' }))
    expect(await screen.findByRole('dialog', { name: '廣場平面圖' })).toBeInTheDocument()

    vp.resize(768)
    await waitFor(() => expect(screen.queryByRole('dialog', { name: '廣場平面圖' })).not.toBeInTheDocument())
    vp.resize(375)
    expect(screen.queryByRole('dialog', { name: '廣場平面圖' })).not.toBeInTheDocument()
  })

  it('navigates between personal practice and the classroom home', async () => {
    mockViewport(1440)
    mockMe(makeMe({ student: true }))
    server.use(
      http.get('/api/catalog', () =>
        HttpResponse.json({
          activities: [],
          topics: [{ id: 't1', title: '自由意志', description: 'desc', book_count: 0, practice_count: 0, is_active: true, title_pending: false, pending_questions: [] }],
        }),
      ),
      http.get('/api/points', () => HttpResponse.json({ balance: 128 })),
    )
    renderApp(null, { route: '/' })
    const nav = await screen.findByRole('navigation', { name: '主導覽' })
    await screen.findByText('目前沒有可選活動的教室。')
    await userEvent.click(within(nav).getByRole('link', { name: /個人練習/ }))
    expect(await screen.findByRole('heading', { level: 1, name: '個人練習' })).toBeInTheDocument()
    expect(await screen.findByRole('heading', { level: 2, name: '自由意志' })).toBeInTheDocument()
    expect(within(nav).getByRole('link', { name: /個人練習/ })).toHaveAttribute('aria-current', 'page')

    await userEvent.click(within(nav).getByRole('link', { name: /我的教室/ }))
    expect(await screen.findByRole('heading', { level: 1, name: '我的教室' })).toBeInTheDocument()
    expect(within(nav).getByRole('link', { name: /我的教室/ })).toHaveAttribute('aria-current', 'page')
  })

  it('shows all landmarks in WorkShell and omits sidebar/footer in FocusShell', async () => {
    mockViewport(1440)
    mockMe(makeMe({ student: true }))
    server.use(
      http.get('/api/catalog', () => HttpResponse.json({ activities: [], topics: [] })),
      http.get('/api/points', () => HttpResponse.json({ balance: 128 })),
    )
    const view = renderApp(null, { route: '/' })
    expect(await screen.findByRole('banner')).toBeInTheDocument()
    expect(screen.getByRole('navigation', { name: '主導覽' })).toBeInTheDocument()
    expect(screen.getByRole('main')).toBeInTheDocument()
    expect(screen.getByRole('contentinfo')).toBeInTheDocument()
    view.unmount()

    server.use(
      http.get('/api/conversations/c1', () =>
        HttpResponse.json({
          id: 'c1',
          conversation_number: 1,
          activity_id: null,
          activity_title: null,
          topic_id: 't1',
          title: '正義是什麼？',
          title_pending: false,
          description: '',
          language: 'zh-TW',
          status: 'active',
          turn_count: 1,
          converge_ready: false,
          created_at: '2026-11-01T00:00:00Z',
          updated_at: '2026-11-01T00:00:00Z',
          ended_at: null,
          is_archived: false,
          classroom_name: null,
          classroom_archived: false,
          messages: [
            { id: 'm1', role: 'student', content: '我認為正義是公平。', source: 'text', question_type: null, created_at: '2026-11-01T00:00:00Z' },
          ],
          generating: false,
          voice_realtime: false,
          guiding_questions: [],
          suggest_end: false,
        }),
      ),
    )
    renderApp(null, { route: '/conversations/c1' })
    const header = await screen.findByRole('banner')
    expect(within(header).getByRole('link', { name: /返回我的對話/ })).toBeInTheDocument()
    expect(await within(header).findByText('對話')).toBeInTheDocument()
    expect(within(header).queryByText('正義是什麼？')).not.toBeInTheDocument()
    expect(await screen.findByRole('heading', { level: 1, name: '正義是什麼？' })).toBeInTheDocument()
    expect(within(header).getByText('宙斯柱廊')).toBeInTheDocument()
    expect(screen.getByText('回合：1')).toBeInTheDocument()
    expect(screen.queryByRole('navigation', { name: '主導覽' })).not.toBeInTheDocument()
    expect(screen.queryByRole('contentinfo')).not.toBeInTheDocument()
  })

  it('hides student points in Topbar when /api/points fails instead of showing 0', async () => {
    mockViewport(1440)
    mockMe(makeMe({ student: true }))
    server.use(
      http.get('/api/catalog', () => HttpResponse.json({ activities: [], topics: [] })),
      http.get('/api/points', () => HttpResponse.json({ error: { code: 'internal', request_id: 'r' } }, { status: 500 })),
    )
    renderApp(null, { route: '/' })
    await screen.findByRole('navigation', { name: '主導覽' })
    const banner = screen.getByRole('banner')
    expect(within(banner).queryByText('點數')).not.toBeInTheDocument()
  })

  it('renders Sidebar and Topbar standalone without errors', () => {
    const me = makeMe({ student: true })
    render(
      <I18nProvider initial="zh-TW">
        <MemoryRouter>
          <Topbar
            me={me}
            role="student"
            area={AREAS_BY_ROLE.student[0]}
            points={42}
            drawerOpen={false}
            sheetOpen={false}
            onOpenDrawer={() => {}}
            onOpenSheet={() => {}}
          />
          <Sidebar
            areas={AREAS_BY_ROLE.student}
            currentArea={AREAS_BY_ROLE.student[0]}
          />
          <PlanSheet
            open={false}
            role="student"
            areas={AREAS_BY_ROLE.student}
            currentArea={AREAS_BY_ROLE.student[0]}
            onClose={() => {}}
          />
        </MemoryRouter>
      </I18nProvider>,
    )
    expect(screen.getByText('42')).toBeInTheDocument()
  })
})
