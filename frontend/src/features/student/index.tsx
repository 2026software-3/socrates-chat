import { TasksPage } from '@/features/tasks/tasks-page'
import { PartsPage } from '@/features/purchase/parts-page'
import { TopicDetailPage } from '@/features/student/topic-detail-page'
import type { Feature } from '@/app/feature'
import { CompanionPage } from './companion-page'

// 選題頁就是首頁（/），由 app/routes.tsx 的 index route 提供，所以這裡沒有自己的路由
export const studentFeature: Feature = {
  routes: [
    { path: '/topics/:topicId', element: <TopicDetailPage />, access: 'member' },
    { path: '/tasks', element: <TasksPage />, access: 'member' },
    { path: '/companion', element: <CompanionPage />, access: 'member' },
    { path: '/companion/dress', element: <CompanionPage dressing />, access: 'member' },
    { path: '/parts', element: <PartsPage />, access: 'member' },
  ],
  nav: [
    { to: '/', labelKey: 'student.nav.available', access: 'member' },
    { to: '/tasks', labelKey: 'tasks.nav', access: 'member' },
    { to: '/parts', labelKey: 'parts.nav', access: 'member' },
  ],
}
