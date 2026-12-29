import { screen, waitFor } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { http } from 'msw'
import type { ComponentType } from 'react'
import { expect, it } from 'vitest'
import '@/i18n/staff'
import { AdminAiJobsPage } from '@/features/admin/admin-ai-jobs-page'
import { AdminsPage } from '@/features/admin/admins-page'
import { AuditLogsPage } from '@/features/admin/audit-logs-page'
import { DiagnosticsPage } from '@/features/admin/diagnostics-page'
import { ErrorFingerprintsPage } from '@/features/admin/error-fingerprints-page'
import { MetricsPage } from '@/features/admin/metrics-page'
import { ServicesPage } from '@/features/admin/services-page'
import { TeachersPage } from '@/features/admin/teachers-page'
import { TopicsPage } from '@/features/admin/topics-page'
import { TracesPage } from '@/features/admin/traces-page'
import { ConversationListPage } from '@/features/chat/conversation-list-page'
import { AdminKeysPage } from '@/features/keys/admin-keys-page'
import { KeysPage } from '@/features/keys/keys-page'
import { SystemAiPage } from '@/features/keys/system-ai-page'
import { CompanionPage } from '@/features/student/companion-page'
import { MyClassroomsPage } from '@/features/student/my-classrooms-page'
import { TasksPage } from '@/features/tasks/tasks-page'
import { RosterPage } from '@/features/teacher/roster-page'
import { SummariesPage } from '@/features/teacher/summaries-page'
import { makeMe, mockMe, renderApp } from '@/test/render'
import { server } from '@/test/server'

/** 資料一直沒回來：只看頁首，不受各頁內容影響。 */
function open(Page: ComponentType) {
  mockMe(makeMe({ admin: true, teacher: true, student: true }))
  server.use(http.get('/api/*', () => new Promise<never>(() => {})))
  mockMe(makeMe({ admin: true, teacher: true, student: true }))
  renderApp(<Page />)
}

it.each<[string, ComponentType, RegExp]>([
  ['服務監控', ServicesPage, /每 30 秒檢查一次/],
  ['診斷', DiagnosticsPage, /保存最近 30 天/],
  ['錯誤指紋', ErrorFingerprintsPage, /依程式位置歸類/],
  ['請求追蹤', TracesPage, /不代表沒有發生過/],
  ['稽核紀錄', AuditLogsPage, /稽核軌跡/],
  ['AI 任務', AdminAiJobsPage, /背景任務/],
  ['教師管理', TeachersPage, /新增教師身分後立即生效/],
  ['管理者', AdminsPage, /新增管理者後立即生效/],
  ['題目庫', TopicsPage, /停用的題目/],
  ['教師 API key', AdminKeysPage, /看不到用量與完整 key/],
  ['系統 AI', SystemAiPage, /都用這裡設定的 key 與模型/],
  ['API key 管理', KeysPage, /之後只顯示末四碼/],
  ['學生總結', SummariesPage, /總結由 AI 產生。已結束的活動對話可以打開看原文/],
  ['我的教室', MyClassroomsPage, /目前有可選活動的教室/],
])('%s keeps its background note behind the info icon', async (_, page, note) => {
  open(page)
  const heading = await screen.findByRole('heading', { level: 1 })
  expect(screen.queryByText(note)).toBeNull()
  await userEvent.click(screen.getByRole('button', { name: `${heading.textContent}說明` }))
  expect(await screen.findByRole('tooltip')).toHaveTextContent(note)
})

it('marks the note about AI summaries with the AI icon', async () => {
  open(SummariesPage)
  expect(await screen.findByRole('button', { name: '學生總結說明' })).toHaveAttribute('data-vedute-info-hint', 'ai')
})

it.each<[string, ComponentType, RegExp]>([
  ['指標', MetricsPage, /traceparent/],
  ['我的對話', ConversationListPage, /可隨時回到原處繼續/],
  ['蘇格拉底', CompanionPage, /搭配並儲存你的蘇格拉底/],
  ['任務', TasksPage, /查看思辨點數與每日/],
  ['學生帳號', RosterPage, /查看學生帳號、所屬教室/],
])('%s has no note that repeats what the page already shows', async (_, page, note) => {
  open(page)
  await screen.findByRole('heading', { level: 1 })
  await waitFor(() => expect(screen.queryByText(note)).toBeNull())
  expect(screen.queryByRole('button', { name: /說明$/ })).toBeNull()
})
