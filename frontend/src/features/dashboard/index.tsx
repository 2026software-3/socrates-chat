import { Navigate, useLocation } from 'react-router'
import type { Feature } from '@/app/feature'

function LegacyDashboardRedirect() {
  const { search } = useLocation()
  return <Navigate to={{ pathname: '/account', search }} replace />
}

export const dashboardFeature: Feature = {
  routes: [{ path: '/dashboard', element: <LegacyDashboardRedirect />, access: 'anyRole' }],
  nav: [],
}
