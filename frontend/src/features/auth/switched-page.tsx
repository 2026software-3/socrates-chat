import { useRef } from 'react'
import { createPortal } from 'react-dom'
import { RotateCw, Users } from 'lucide-react'
import { AuthActions, AuthCard, AuthFrame, AuthHeading } from '@/components/auth-frame'
import { Button } from '@/components/vedute/button'
import { useT } from '@/i18n'
import { useCoveringDialog } from '@/lib/use-covering-dialog'

/** 蓋住原本的頁面而不移除它：原帳號重新登入後，沒送出的輸入還在。 */
export function SwitchedPage() {
  const t = useT()
  const continueRef = useRef<HTMLAnchorElement>(null)
  const dialogRef = useCoveringDialog(continueRef)

  // 放在 body：底下頁面開著視窗時，#root 對報讀器是隱藏的
  return createPortal(
    <dialog
      ref={dialogRef}
      role="alertdialog"
      aria-labelledby="switched-title"
      onCancel={(event) => event.preventDefault()}
      className="pointer-events-auto fixed inset-0 m-0 h-full max-h-none w-full max-w-none overflow-y-auto border-0 bg-paper p-0"
    >
      <AuthFrame>
        <AuthCard>
          <AuthHeading id="switched-title" icon={Users} title={t('switched.title')}>{t('switched.body')}</AuthHeading>
          <AuthActions>
            {/* 整頁重新載入，清掉前一個帳號留在記憶體裡的資料 */}
            <Button asChild>
              <a ref={continueRef} href="/">
                {t('switched.continue')}
                <RotateCw aria-hidden="true" />
              </a>
            </Button>
          </AuthActions>
        </AuthCard>
      </AuthFrame>
    </dialog>,
    document.body,
  )
}
