import type { ReactElement } from 'react'
import { Toaster } from '@/components/ui/sonner'
import type { Lang } from '@/i18n/define'
import { http, HttpResponse } from 'msw'
import type { Classroom, Roles, StudentRow } from '@/lib/types'
import { makeMe, mockMe, renderApp } from '@/test/render'
import { server } from '@/test/server'

export const ROOM_A = 'aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa'
export const ROOM_B = 'bbbbbbbb-bbbb-4bbb-8bbb-bbbbbbbbbbbb'

export const student = (email: string | null, over: Partial<StudentRow> = {}): StudentRow => ({
  email,
  student_number: '12345678A',
  display_name: null,
  id: '11111111-1111-4111-8111-111111111111',
  has_account: true,
  disabled: false,
  completed_conversations: 0,
  ...over,
})

export const classroom = (id: string, name: string): Classroom => ({
  id,
  name,
  year_label: null,
  description: null,
  created_at: '2026-01-01T00:00:00Z',
  is_archived: false,
  updated_at: '2026-01-01T00:00:00Z',
  ai_model_missing: false,
  student_count: 0,
  active_activity_count: 0,
  next_closes_at: null,
})

export function mockClassrooms(list: Classroom[] = [classroom(ROOM_A, '2026 春季班'), classroom(ROOM_B, '2026 秋季班')]) {
  server.use(http.get('/api/classrooms', () => HttpResponse.json(list)))
}

export function renderTeacherPage(ui: ReactElement, lang?: Lang, roles: Partial<Roles> = { teacher: true }) {
  // sonner 需要 matchMedia，jsdom 沒有
  if (typeof window.matchMedia !== 'function') {
    window.matchMedia = ((query: string) => ({
      matches: true,
      media: query,
      onchange: null,
      addEventListener: () => {},
      removeEventListener: () => {},
      addListener: () => {},
      removeListener: () => {},
      dispatchEvent: () => false,
    })) as typeof window.matchMedia
  }
  mockMe(makeMe(roles, { language: lang ?? 'zh-TW' }))
  return renderApp(
    <>
      {ui}
      <Toaster />
    </>,
    { lang },
  )
}
