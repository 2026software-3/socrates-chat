import { useLocation } from 'react-router'

export function useClassroomsBase(): string {
  const { pathname } = useLocation()
  return pathname.startsWith('/admin') ? '/admin/classrooms' : '/teacher/classrooms'
}
