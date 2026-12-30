import { useCallback } from 'react'
import { useAuth } from '@/auth/auth-context'
import { useToast } from '@/components/vedute/toast-context'
import { errorText, useT } from '@/i18n'

const NOTICE = 'sign-out-failed'

/** 登出；伺服器沒有確認時留在原頁說明原因，可以重試。 */
export function useSignOut(): () => Promise<void> {
  const { logout } = useAuth()
  const t = useT()
  const toast = useToast()
  return useCallback(async function signOut() {
    try {
      await logout()
      toast.dismiss(NOTICE)
    } catch (error) {
      toast.error(errorText(t, error), {
        id: NOTICE,
        action: {
          label: t('common.retry'),
          onClick: () => void signOut(), // 結果出來前訊息先留著
        },
      })
    }
  }, [logout, t, toast])
}
