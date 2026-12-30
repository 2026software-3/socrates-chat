import { TasksPage } from '@/features/tasks/tasks-page'
import { PartsPage } from '@/features/purchase/parts-page'
import { TopicDetailPage } from '@/features/student/topic-detail-page'
import { PracticePage } from '@/features/student/practice-page'
import { ClassroomActivitiesPage } from '@/features/student/classroom-activities-page'
import type { Feature } from '@/app/feature'
import { openScreens } from '@/lib/open-screens'
import { CompanionPage } from './companion-page'

export const studentFeature: Feature = {
  routes: [
    { path: '/classrooms/:classroomId/activities', element: <ClassroomActivitiesPage />, access: 'member' },
    { path: '/practice', element: <PracticePage />, access: 'member' },
    { path: '/practice/:topicId', element: <TopicDetailPage />, access: 'member' },
    { path: '/topics/:topicId', element: <TopicDetailPage />, access: 'member' },
    { path: '/tasks', element: <TasksPage />, access: 'member' },
    ...(openScreens.companion ? [
      // Separate keys, so each page reads the outfits again and shows what the other one just saved.
      { path: '/companion', element: <CompanionPage key="looks" />, access: 'member' as const },
      { path: '/companion/dress', element: <CompanionPage key="dress" dressing />, access: 'member' as const },
    ] : []),
    { path: '/parts', element: <PartsPage />, access: 'member' },
  ],
  nav: [
    { to: '/', labelKey: 'student.nav.available', access: 'member' },
    { to: '/tasks', labelKey: 'tasks.nav', access: 'member' },
    { to: '/parts', labelKey: 'parts.nav', access: 'member' },
  ],
}
