import { LogOut, UserX } from 'lucide-react'
import { useSignOut } from '@/auth/use-sign-out'
import { AuthActions, AuthCard, AuthFrame, AuthHeading } from '@/components/auth-frame'
import { Button } from '@/components/vedute/button'
import { useT } from '@/i18n'

export function DisabledPage() {
  const t = useT()
  const signOut = useSignOut()
  return (
    <AuthFrame>
      <AuthCard role="alertdialog" aria-labelledby="disabled-title">
        <AuthHeading id="disabled-title" icon={UserX} title={t('disabled.title')}>{t('disabled.body')}</AuthHeading>
        <AuthActions>
          <Button onClick={() => void signOut()}>
            {t('disabled.back')}
            <LogOut aria-hidden="true" />
          </Button>
        </AuthActions>
      </AuthCard>
    </AuthFrame>
  )
}
