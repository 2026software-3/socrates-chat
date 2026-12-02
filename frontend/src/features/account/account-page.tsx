import { useAuth } from '@/auth/auth-context'
import { Page } from '@/components/page'
import { PersonalDashboardContent } from '@/features/dashboard/personal-dashboard-page'
import { ProfileForm } from '@/features/dashboard/profile-form'
import { useT } from '@/i18n'

export function AccountPage() {
  const t = useT()
  const auth = useAuth()
  if (auth.status !== 'authed') return null
  if (auth.me.roles.student) {
    return (
      <Page title={t('account.title')}>
        <ProfileForm />
        <PersonalDashboardContent />
      </Page>
    )
  }
  return (
    <Page title={t('account.title')}>
      <ProfileForm />
    </Page>
  )
}
