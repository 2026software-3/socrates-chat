import { useCallback } from 'react'
import { toast } from 'sonner'
import { useAuth } from '@/auth/auth-context'
import { errorText, useT } from '@/i18n'

const NOTICE = 'sign-out-failed'

/** 登出；伺服器沒有確認時留在原頁說明原因，可以重試。 */
export function useSignOut(): () => Promise<void> {
  const { logout } = useAuth()
  const t = useT()
  return useCallback(async function signOut() {
    try {
      await logout()
      toast.dismiss(NOTICE)
    } catch (error) {
      toast.error(errorText(t, error), {
        id: NOTICE,
        action: {
          label: t('common.retry'),
          onClick: (event) => {
            event.preventDefault() // 結果出來前先留著，否則很快又失敗時，新訊息會跟著舊的一起消失
            void signOut()
          },
        },
      })
    }
  }, [logout, t])
}
