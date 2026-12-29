import { Link, Navigate, Outlet, Route, Routes, useLocation } from 'react-router'
import { hasAnyRole, useAuth } from '@/auth/auth-context'
import { canAccess, type Access, type Feature } from '@/app/feature'
import { Layout } from '@/app/layout'
import { RouteErrorBoundary } from '@/app/route-error-boundary'
import { ErrorBlock, LoadingBlock, Page } from '@/components/page'
import { canMove } from '@/components/vedute/entry/can-move'
import { accountFeature } from '@/features/account'
import { adminFeature, opsNav } from '@/features/admin'
import { MaintenancePage } from '@/features/announcements/maintenance-page'
import { DisabledPage } from '@/features/auth/disabled-page'
import { LoginPage } from '@/features/auth/login-page'
import { ChangePasswordPage } from '@/features/auth/change-password-page'
import { PendingPage } from '@/features/auth/pending-page'
import { SwitchedPage } from '@/features/auth/switched-page'
import { chatFeature } from '@/features/chat'
import { complaintsFeature } from '@/features/complaints'
import { dashboardFeature } from '@/features/dashboard'
import { PrivacyPage } from '@/features/privacy/privacy-page'
import { studentFeature } from '@/features/student'
import { MyClassroomsPage } from '@/features/student/my-classrooms-page'
import { teacherFeature } from '@/features/teacher'
import { useT } from '@/i18n'
import type { Me, Roles } from '@/lib/types'
import { hasLoggedInBefore } from '@/lib/returning'
import { cn } from 'cn'
import { Suspense, useState, type ReactNode } from 'react'

export const features: Feature[] = [studentFeature, chatFeature, dashboardFeature, accountFeature, teacherFeature, complaintsFeature, adminFeature]
const allNav = features.flatMap((f) => f.nav)
const staffNav = allNav.filter((n) => n.access !== 'member')

const isOpsAdmin = (roles: Roles) => roles.admin && !roles.teacher && !roles.student

const participates = (roles: Roles) => roles.student

/** 還不知道要去入口還是內頁：只鋪入口一開始的底色（故事是墨色銅版，登入與靜態版是紙色），不畫任何一頁的 skeleton */
function Opening() {
  const t = useT()
  const [paper] = useState(() => hasLoggedInBefore() || !canMove())
  return (
    <div role="status" className={cn('min-h-svh', paper ? 'bg-paper' : 'bg-ink')}>
      <span className="sr-only">{t('common.loading')}</span>
    </div>
  )
}

function Shell() {
  const auth = useAuth()
  if (auth.status === 'loading') return <Opening />
  if (auth.status === 'error') {
    return (
      <div className="p-4">
        <ErrorBlock error={undefined} onRetry={() => void auth.refresh()} />
      </div>
    )
  }
  if (auth.status === 'anon') return <Navigate to="/login" replace />
  if (auth.status === 'disabled') return <DisabledPage />
  if (auth.status === 'maintenance') return <MaintenancePage />
  return (
    <>
      <SignedIn me={auth.me} />
      {auth.switched && <SwitchedPage />}
    </>
  )
}

function SignedIn({ me }: { me: Me }) {
  const { pathname } = useLocation()
  if (me.must_change_password) return <ChangePasswordPage />
  if (!hasAnyRole(me.roles)) return <PendingPage />
  return (
    <Layout me={me} nav={isOpsAdmin(me.roles) ? opsNav : participates(me.roles) ? allNav : staffNav}>
      <RouteErrorBoundary pathname={pathname}>
        <Suspense fallback={<LoadingBlock />}>
          <Outlet />
        </Suspense>
      </RouteErrorBoundary>
    </Layout>
  )
}

function RequireAccess({ access, children }: { access: Access; children: ReactNode }) {
  const auth = useAuth()
  const t = useT()
  const { pathname } = useLocation()
  if (auth.status !== 'authed') return null
  if (isOpsAdmin(auth.me.roles) && !pathname.startsWith('/admin') && access !== 'any') return <Navigate to="/admin" replace />
  if (access === 'member' && !participates(auth.me.roles)) return <Navigate to="/teacher/classrooms" replace />
  if (!canAccess(access, auth.me.roles)) {
    return (
      <Page title={t('error.forbidden')}>
        <Link to="/" className="underline">
          {t('nav.home')}
        </Link>
      </Page>
    )
  }
  return <>{children}</>
}

function Home() {
  const auth = useAuth()
  const { hash, search } = useLocation()
  if (auth.status === 'authed' && isOpsAdmin(auth.me.roles)) return <Navigate to="/admin" replace />
  if (auth.status === 'authed' && !participates(auth.me.roles)) return <Navigate to="/teacher/classrooms" replace />
  if (hash === '#practice') return <Navigate to={`/practice${search}`} replace />
  return <MyClassroomsPage />
}

function NotFoundPage() {
  const t = useT()
  return (
    <Page title={t('error.not_found')}>
      <Link to="/" className="underline">
        {t('nav.home')}
      </Link>
    </Page>
  )
}

export function AppRoutes() {
  return (
    <Routes>
      <Route path="/login" element={<LoginPage />} />
      <Route path="/privacy" element={<PrivacyPage />} />
      <Route element={<Shell />}>
        <Route index element={<Home />} />
        {features.flatMap((f) =>
          f.routes.map((r) => (
            <Route key={r.path} path={r.path} element={<RequireAccess access={r.access}>{r.element}</RequireAccess>} />
          )),
        )}
        <Route path="/teacher/dashboard" element={<Navigate to="/teacher/classrooms" replace />} />
        <Route path="/teacher/activities" element={<Navigate to="/teacher/classrooms" replace />} />
        <Route path="*" element={<NotFoundPage />} />
      </Route>
    </Routes>
  )
}
