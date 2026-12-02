import type { Feature } from '@/app/feature'
import { AccountPage } from '@/features/account/account-page'

export const accountFeature: Feature = {
  routes: [{ path: '/account', element: <AccountPage />, access: 'anyRole' }],
  nav: [],
}
