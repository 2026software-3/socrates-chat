import { RotateCw, Users } from 'lucide-react'
import { AuthActions, AuthCard, AuthFrame, AuthHeading } from '@/components/auth-frame'
import { Button } from '@/components/vedute/button'
import { useT } from '@/i18n'

export function SwitchedPage() {
  const t = useT()
  return (
    <AuthFrame>
      <AuthCard role="alertdialog" aria-labelledby="switched-title">
        <AuthHeading id="switched-title" icon={Users} title={t('switched.title')}>{t('switched.body')}</AuthHeading>
        <AuthActions>
          {/* 整頁重新載入，清掉前一個帳號留在記憶體裡的資料 */}
          <Button asChild>
            <a href="/">
              {t('switched.continue')}
              <RotateCw aria-hidden="true" />
            </a>
          </Button>
        </AuthActions>
      </AuthCard>
    </AuthFrame>
  )
}
