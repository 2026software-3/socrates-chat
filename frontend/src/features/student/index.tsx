import { TasksPage } from '@/features/tasks/tasks-page'
import { PartsPage } from '@/features/purchase/parts-page'
import { TopicDetailPage } from '@/features/student/topic-detail-page'
import { PracticePage } from '@/features/student/practice-page'
import { ClassroomActivitiesPage } from '@/features/student/classroom-activities-page'
import type { Feature } from '@/app/feature'
import { CompanionPage } from './companion-page'

export const studentFeature: Feature = {
  routes: [
    { path: '/classrooms/:classroomId/activities', element: <ClassroomActivitiesPage />, access: 'member' },
    { path: '/practice', element: <PracticePage />, access: 'member' },
    { path: '/practice/:topicId', element: <TopicDetailPage />, access: 'member' },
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
