import { roundFromHash } from '@/lib/round-hash'
import { openScreens } from '@/lib/open-screens'
import type { MessageKey } from '@/i18n'
import type { Roles } from '@/lib/types'
import type { Place } from '../entry/plan'

export type ShellRole = 'student' | 'teacher' | 'admin'

/** 每個區域是阿哥拉的一棟建築；位置與希臘文地名在 entry/plan.ts，入口和內頁共用同一份 */
export type BuildingId = Place

export type HeaderWash = 'aerugo' | 'ochra' | 'caeruleum' | 'none'

export const HEADER_WASH: Record<BuildingId, HeaderWash> = {
  south: 'aerugo',
  tholos: 'none',
  zeus: 'caeruleum',
  heroes: 'ochra',
  hephaistos: 'none',
  metroon: 'none',
  basileios: 'none',
}

export const buildingNameKey = (building: BuildingId): MessageKey => `entry.${building}`

export type AreaSubTab = {
  to: string
  labelKey: MessageKey
  matchPrefix?: boolean
}

export type ShellArea = {
  id: string
  numeral: string
  to: string
  labelKey: MessageKey
  shortLabelKey?: MessageKey
  building: BuildingId
  subTabs?: AreaSubTab[]
}

export const AREAS_BY_ROLE: Record<ShellRole, ShellArea[]> = {
  student: [
    { id: 'classrooms', numeral: 'Α', to: '/', labelKey: 'shell.area.student.classrooms', building: 'south' },
    { id: 'practice', numeral: 'Β', to: '/practice', labelKey: 'shell.area.student.practice', building: 'tholos' },
    { id: 'conversations', numeral: 'Γ', to: '/conversations', labelKey: 'shell.area.student.conversations', building: 'zeus' },
    {
      id: 'tasks',
      numeral: 'Δ',
      to: '/tasks',
      labelKey: 'shell.area.student.tasks',
      shortLabelKey: 'shell.area.student.tasks.short',
      building: 'heroes',
    },
    {
      id: 'companion',
      numeral: 'Ε',
      to: openScreens.companion ? '/companion' : '/parts',
      labelKey: 'shell.area.student.companion',
      shortLabelKey: 'shell.area.student.companion.short',
      building: 'hephaistos',
      subTabs: openScreens.companion ? [
        { to: '/companion', labelKey: 'companion.looks' },
        { to: '/companion/dress', labelKey: 'companion.dress' },
        { to: '/parts', labelKey: 'companion.store' },
      ] : undefined,
    },
    {
      id: 'profile',
      numeral: 'ΣΤ',
      to: '/account',
      labelKey: 'shell.area.student.profile',
      shortLabelKey: 'shell.area.student.profile.short',
      building: 'metroon',
    },
  ],
  teacher: [
    {
      id: 'classrooms',
      numeral: 'Α',
      to: '/teacher/classrooms',
      labelKey: 'shell.area.teacher.classrooms',
      building: 'south',
      subTabs: [
        { to: '/teacher/classrooms', labelKey: 'shell.area.teacher.classrooms' },
        { to: '/teacher/keys', labelKey: 'keys.nav' },
      ],
    },
    { id: 'topics', numeral: 'Β', to: '/teacher/topics', labelKey: 'shell.area.teacher.topics', building: 'metroon' },
    {
      id: 'books',
      numeral: 'Γ',
      to: '/teacher/books',
      labelKey: 'shell.area.teacher.books',
      shortLabelKey: 'shell.area.teacher.books.short',
      building: 'heroes',
    },
    {
      id: 'roster',
      numeral: 'Δ',
      to: '/teacher/roster',
      labelKey: 'shell.area.teacher.roster',
      shortLabelKey: 'shell.area.teacher.roster.short',
      building: 'basileios',
    },
    { id: 'summaries', numeral: 'Ε', to: '/teacher/summaries', labelKey: 'shell.area.teacher.summaries', building: 'zeus' },
  ],
  admin: [
    { id: 'overview', numeral: 'Α', to: '/admin', labelKey: 'shell.area.admin.overview', building: 'basileios' },
    { id: 'classrooms', numeral: 'Β', to: '/admin/classrooms', labelKey: 'shell.area.admin.classrooms', building: 'south' },
    {
      id: 'teachers',
      numeral: 'Γ',
      to: '/admin/teachers',
      labelKey: 'shell.area.admin.teachers',
      building: 'hephaistos',
      subTabs: [
        { to: '/admin/teachers', labelKey: 'admin.nav.teachers' },
        { to: '/admin/admins', labelKey: 'admin.nav.admins' },
        { to: '/admin/teachers/keys', labelKey: 'keys.nav' },
      ],
    },
    {
      id: 'books',
      numeral: 'Δ',
      to: '/admin/books',
      labelKey: 'shell.area.admin.books',
      shortLabelKey: 'shell.area.admin.books.short',
      building: 'heroes',
    },
    {
      id: 'topics',
      numeral: 'Ε',
      to: '/admin/topics',
      labelKey: 'shell.area.admin.topics',
      shortLabelKey: 'shell.area.admin.topics.short',
      building: 'metroon',
    },
    {
      id: 'settings',
      numeral: 'ΣΤ',
      to: '/admin/system-ai',
      labelKey: 'shell.area.admin.settings',
      shortLabelKey: 'shell.area.admin.settings.short',
      building: 'tholos',
      subTabs: [
        { to: '/admin/system-ai', labelKey: 'systemAi.nav' },
        { to: '/admin/announcements', labelKey: 'admin.nav.announcements' },
        { to: '/admin/tasks', labelKey: 'tasks.admin' },
        { to: '/admin/parts', labelKey: 'parts.admin' },
      ],
    },
    {
      id: 'logs',
      numeral: 'Ζ',
      to: '/admin/diagnostics',
      labelKey: 'shell.area.admin.logs',
      shortLabelKey: 'shell.area.admin.logs.short',
      building: 'zeus',
      subTabs: [
        { to: '/admin/diagnostics', labelKey: 'admin.nav.diagnostics' },
        { to: '/admin/diagnostics/fingerprints', labelKey: 'admin.fp.link' },
        { to: '/admin/traces', labelKey: 'admin.trace.link', matchPrefix: true },
        { to: '/admin/services', labelKey: 'admin.nav.services' },
        { to: '/admin/metrics', labelKey: 'admin.nav.metrics' },
        { to: '/admin/ai-jobs', labelKey: 'admin.nav.aiJobs' },
        { to: '/admin/audit-logs', labelKey: 'admin.nav.auditLogs' },
        { to: '/admin/complaints', labelKey: 'complaints.admin.nav' },
      ],
    },
  ],
}

export const FREQUENT_AREA_IDS: Record<ShellRole, readonly string[]> = {
  student: ['classrooms', 'practice', 'conversations'],
  teacher: ['classrooms', 'topics', 'summaries'],
  admin: ['overview', 'classrooms', 'teachers'],
}

export const ROLE_HOME: Record<ShellRole, string> = {
  student: '/',
  teacher: '/teacher/classrooms',
  admin: '/admin',
}

function matchesPrefix(pathname: string, prefix: string): boolean {
  return pathname === prefix || pathname.startsWith(`${prefix}/`)
}

export function resolveShellRole(pathname: string, roles: Roles): ShellRole {
  if (matchesPrefix(pathname, '/admin') && roles.admin) return 'admin'
  if (matchesPrefix(pathname, '/teacher') && roles.teacher) return 'teacher'
  if (roles.student) return 'student'
  if (roles.teacher) return 'teacher'
  return 'admin'
}

export function resolveCurrentArea(role: ShellRole, pathname: string, hash: string): ShellArea | undefined {
  const areas = AREAS_BY_ROLE[role]
  const byId = (id: string) => areas.find((a) => a.id === id)

  if (role === 'student') {
    if (pathname === '/') return hash === '#practice' ? byId('practice') : byId('classrooms')
    if (matchesPrefix(pathname, '/classrooms')) return byId('classrooms')
    if (matchesPrefix(pathname, '/practice')) return byId('practice')
    if (matchesPrefix(pathname, '/topics')) return byId('classrooms')
    if (matchesPrefix(pathname, '/conversations')) return byId('conversations')
    if (matchesPrefix(pathname, '/tasks')) return byId('tasks')
    if (matchesPrefix(pathname, '/companion') || matchesPrefix(pathname, '/parts')) return byId('companion')
    if (matchesPrefix(pathname, '/account')) return byId('profile')
    return undefined
  }

  if (role === 'teacher') {
    if (matchesPrefix(pathname, '/teacher/classrooms') || matchesPrefix(pathname, '/teacher/keys')) return byId('classrooms')
    if (matchesPrefix(pathname, '/teacher/topics')) return byId('topics')
    if (matchesPrefix(pathname, '/teacher/books')) return byId('books')
    if (matchesPrefix(pathname, '/teacher/roster')) return byId('roster')
    if (matchesPrefix(pathname, '/teacher/summaries')) return byId('summaries')
    return undefined
  }

  if (pathname === '/admin') return byId('overview')
  if (matchesPrefix(pathname, '/admin/classrooms') || matchesPrefix(pathname, '/admin/roster')) return byId('classrooms')
  if (matchesPrefix(pathname, '/admin/teachers') || matchesPrefix(pathname, '/admin/admins')) return byId('teachers')
  if (matchesPrefix(pathname, '/admin/books')) return byId('books')
  if (matchesPrefix(pathname, '/admin/topics')) return byId('topics')
  if (
    matchesPrefix(pathname, '/admin/system-ai') ||
    matchesPrefix(pathname, '/admin/announcements') ||
    matchesPrefix(pathname, '/admin/tasks') ||
    matchesPrefix(pathname, '/admin/parts')
  ) {
    return byId('settings')
  }
  if (
    matchesPrefix(pathname, '/admin/diagnostics') ||
    matchesPrefix(pathname, '/admin/traces') ||
    matchesPrefix(pathname, '/admin/services') ||
    matchesPrefix(pathname, '/admin/metrics') ||
    matchesPrefix(pathname, '/admin/ai-jobs') ||
    matchesPrefix(pathname, '/admin/audit-logs') ||
    matchesPrefix(pathname, '/admin/complaints')
  ) {
    return byId('logs')
  }
  return undefined
}

export function resolveAreaSubTabs(area: ShellArea | undefined, pathname: string): AreaSubTab[] | undefined {
  if (!area?.subTabs?.length) return undefined
  return area.subTabs.some(
    (tab) => tab.to === pathname || (tab.matchPrefix === true && pathname.startsWith(`${tab.to}/`)),
  )
    ? area.subTabs
    : undefined
}

export type FocusConfig = {
  backTo: string
  backLabelKey: MessageKey
  titleKey: MessageKey
  numeral: string
  building: BuildingId
}

const CONVERSATION_RE = /^\/conversations\/([^/]+)$/
const ARGUMENT_TREE_RE = /^\/conversations\/([^/]+)\/argument-tree$/
const TRANSCRIPT_RE = /^\/(teacher|admin)\/classrooms\/([^/]+)\/conversations\/([^/]+)$/
const STUDENT_SUMMARY_RE = /^\/(teacher|admin)\/classrooms\/([^/]+)\/students\/([^/]+)$/

export function resolveFocusConfig(pathname: string, role: ShellRole, hash = ''): FocusConfig | null {
  if (CONVERSATION_RE.test(pathname)) {
    return {
      // 從邏輯樹跳到某一回合時，返回的是邏輯樹
      ...(roundFromHash(hash) === null
        ? { backTo: '/conversations', backLabelKey: 'shell.focus.backToConversations' as const }
        : { backTo: `${pathname}/argument-tree`, backLabelKey: 'shell.focus.backToArgumentTree' as const }),
      titleKey: 'shell.focus.conversation',
      numeral: 'Γ',
      building: 'zeus',
    }
  }
  const argumentTree = pathname.match(ARGUMENT_TREE_RE)
  if (argumentTree) {
    return {
      backTo: `/conversations/${argumentTree[1]}#summary`,
      backLabelKey: 'shell.focus.backToConversation',
      titleKey: 'shell.focus.argumentTree',
      numeral: 'Γ',
      building: 'zeus',
    }
  }
  const teacherTree = pathname.match(/^(\/teacher\/classrooms\/[^/]+\/conversations\/[^/]+)\/argument-tree$/)
  if (teacherTree) {
    return {
      backTo: teacherTree[1]!,
      backLabelKey: 'shell.focus.backToTranscript',
      titleKey: 'shell.focus.argumentTree',
      numeral: 'Ε',
      building: 'zeus',
    }
  }
  const transcript = pathname.match(TRANSCRIPT_RE)
  if (transcript) {
    const [, prefix, classroomId] = transcript
    return {
      backTo: `/${prefix}/classrooms/${classroomId}`,
      backLabelKey: 'shell.focus.backToClassroom',
      titleKey: 'shell.focus.transcript',
      numeral: prefix === 'admin' || role === 'admin' ? 'Ζ' : 'Ε',
      building: 'zeus',
    }
  }
  const summary = pathname.match(STUDENT_SUMMARY_RE)
  if (summary) {
    const [, prefix, classroomId] = summary
    return {
      backTo: `/${prefix}/classrooms/${classroomId}/students`,
      backLabelKey: 'shell.focus.backToStudents',
      titleKey: 'shell.focus.summary',
      numeral: prefix === 'admin' || role === 'admin' ? 'Ζ' : 'Ε',
      building: 'zeus',
    }
  }
  return null
}

export function availableSwitchRoles(roles: Roles, current: ShellRole): ShellRole[] {
  const all: ShellRole[] = []
  if (roles.student) all.push('student')
  if (roles.teacher) all.push('teacher')
  if (roles.admin) all.push('admin')
  return all.filter((r) => r !== current)
}
