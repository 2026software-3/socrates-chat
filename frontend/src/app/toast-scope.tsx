import type { ReactNode } from 'react'
import { useAuth } from '@/auth/auth-context'
import { ToastProvider } from '@/components/vedute/toaster'

/** 登出、換帳號，或這個分頁的帳號被別的分頁換掉時，前一個帳號的通知全部清掉。 */
export function ToastScope({ children }: { children: ReactNode }) {
  const auth = useAuth()
  return <ToastProvider accountKey={auth.status === 'authed' && !auth.switched ? auth.me.id : undefined}>{children}</ToastProvider>
}
