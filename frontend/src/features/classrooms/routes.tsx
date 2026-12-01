import type { AppRoute } from '@/app/feature'
import {
  ClassroomActivityPage,
  ClassroomPage,
  ClassroomStudentPage,
  ClassroomStudentsPage,
  ClassroomsPage,
  TranscriptPage,
} from '@/features/staff'

export function classroomRoutes(prefix: '/teacher' | '/admin', access: AppRoute['access']): AppRoute[] {
  const base = `${prefix}/classrooms`
  return [
    { path: base, element: <ClassroomsPage />, access },
    { path: `${base}/:classroomId`, element: <ClassroomPage />, access },
    { path: `${base}/:classroomId/students`, element: <ClassroomStudentsPage />, access },
    { path: `${base}/:classroomId/students/:studentId`, element: <ClassroomStudentPage />, access },
    { path: `${base}/:classroomId/activities/:activityId`, element: <ClassroomActivityPage />, access },
    { path: `${base}/:classroomId/conversations/:conversationId`, element: <TranscriptPage />, access },
  ]
}
