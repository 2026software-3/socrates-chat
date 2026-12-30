import { useMemo, useLayoutEffect, useRef, useState, type ReactNode } from 'react'
import { useT } from '@/i18n'
import { Toast, type ToastNotification } from './toast'
import { ToastContext, ToastSlotContext, type ToastApi, type ToastId } from './toast-context'
import { useToastHost } from './toast-host'

type Notices = { latest: ToastNotification | null; background: ToastNotification[] }

const NONE: Notices = { latest: null, background: [] }

function add(notices: Notices, notice: ToastNotification, background: boolean): Notices {
  if (!background) return { ...notices, latest: notice }
  const known = notices.background.some(({ id }) => id === notice.id)
  return {
    ...notices,
    background: known
      ? notices.background.map((other) => (other.id === notice.id ? notice : other))
      : [...notices.background, notice],
  }
}

function remove(notices: Notices, target: Parameters<ToastApi['dismiss']>[0]): Notices {
  const matches = typeof target === 'function' ? target : (id: ToastId) => id === target
  const latest = notices.latest && matches(notices.latest.id) ? null : notices.latest
  const background = notices.background.filter(({ id }) => !matches(id))
  return latest === notices.latest && background.length === notices.background.length ? notices : { latest, background }
}

let count = 0

/** `accountKey` 改變（登出、換帳號）時清空，前一個帳號晚到的結果也不再顯示。 */
export function ToastProvider({ accountKey, children }: { accountKey?: string; children: ReactNode }) {
  const t = useT()
  const [notices, setNotices] = useState(NONE)
  const [owner, setOwner] = useState(accountKey)
  if (owner !== accountKey) {
    setOwner(accountKey)
    setNotices(NONE)
  }

  const current = useRef<ToastApi>(null)
  const api = useMemo(() => {
    void accountKey // 每個帳號一份，舊的那份就此失效
    const show = (kind: ToastNotification['kind']): ToastApi['success'] => (message, { id = `toast-${++count}`, action, background = false } = {}) => {
      if (current.current === toast) setNotices((all) => add(all, { id, kind, message, action }, background))
      return id
    }
    const toast: ToastApi = {
      success: show('success'),
      info: show('info'),
      error: show('error'),
      dismiss: (target) => { if (current.current === toast) setNotices((all) => remove(all, target)) },
    }
    return toast
  }, [accountKey])
  useLayoutEffect(() => { current.current = api }, [api])

  const notification = notices.latest ?? notices.background[0] ?? null
  const { host, registerSlot } = useToastHost(notification)

  return (
    <ToastContext value={api}>
      <ToastSlotContext value={registerSlot}>
        {children}
        <Toast notification={notification} dismissLabel={t('common.dismissToast')} onDismiss={api.dismiss} container={host} />
      </ToastSlotContext>
    </ToastContext>
  )
}
