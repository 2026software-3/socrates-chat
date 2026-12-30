import { RotateCw, Wrench } from 'lucide-react'
import { Link } from 'react-router'
import { useAuth } from '@/auth/auth-context'
import { AuthActions, AuthCard, AuthFrame, AuthHeading } from '@/components/auth-frame'
import { Button } from '@/components/vedute/button'
import { useT } from '@/i18n'
import { usePolling } from '@/lib/use-polling'
import { AnnouncementBanners } from './announcement-banner'
import { useAnnouncements } from './use-announcements'

const RECHECK_MS = 30_000

export function MaintenancePage() {
  const t = useT()
  const auth = useAuth()
  const data = useAnnouncements()

  usePolling(async (signal) => { await auth.refresh(signal) }, RECHECK_MS)

  return (
    <AuthFrame>
      {data ? <AnnouncementBanners items={data.announcements} dismissible={false} /> : null}
      <AuthCard aria-labelledby="maintenance-title">
        <AuthHeading id="maintenance-title" icon={Wrench} gesture="rock" title={t('maintenance.title')}>{t('maintenance.body')}</AuthHeading>
        <AuthActions>
          <Button onClick={() => void auth.refresh()}>
            {t('maintenance.recheck')}
            <RotateCw aria-hidden="true" />
          </Button>
          <Button asChild variant="link" className="px-0!">
            <Link to="/login">{t('maintenance.adminLogin')}</Link>
          </Button>
        </AuthActions>
      </AuthCard>
    </AuthFrame>
  )
}
