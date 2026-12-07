import type { ReactNode } from 'react'
import type { MessageKey } from '@/i18n'
import type { Roles } from '@/lib/types'

export type Access = 'member' | 'teacher' | 'studentOrTeacher' | 'admin' | 'anyRole'

export type AppRoute = { path: string; element: ReactNode; access: Access }
export type NavItem = { to: string; labelKey: MessageKey; access: Access }

export type Feature = { routes: AppRoute[]; nav: NavItem[] }

export function canAccess(access: Access, roles: Roles): boolean {
  switch (access) {
    case 'member':
      return roles.admin || roles.teacher || roles.student
    case 'teacher':
      return roles.admin || roles.teacher
    case 'studentOrTeacher':
      return roles.teacher || roles.student
    case 'admin':
      return roles.admin
    case 'anyRole':
      return roles.admin || roles.teacher || roles.student
  }
}
