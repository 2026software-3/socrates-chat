import { Hourglass, RotateCw } from 'lucide-react'
import { useAuth, useMe } from '@/auth/auth-context'
import { useSignOut } from '@/auth/use-sign-out'
import { AuthActions, AuthCard, AuthFrame, AuthHeading } from '@/components/auth-frame'
import { Button } from '@/components/vedute/button'
import { useT } from '@/i18n'

export function PendingPage() {
  const t = useT()
  const me = useMe()
  const { refresh } = useAuth()
  const signOut = useSignOut()
  return (
    <AuthFrame>
      <AuthCard role="alertdialog" aria-labelledby="pending-title">
        <AuthHeading id="pending-title" icon={Hourglass} gesture="turn" title={t('pending.title')}>{t('pending.body')}</AuthHeading>
        <p className="type-note text-ink-soft wrap-anywhere">{t('pending.email', { email: me.email ?? '' })}</p>
        <AuthActions>
          <Button onClick={() => void refresh()}>
            {t('pending.recheck')}
            <RotateCw aria-hidden="true" />
          </Button>
          <Button variant="link" className="px-0!" onClick={() => void signOut()}>{t('pending.switch')}</Button>
        </AuthActions>
      </AuthCard>
    </AuthFrame>
  )
}
