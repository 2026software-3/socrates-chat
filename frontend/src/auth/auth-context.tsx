import { createContext, useCallback, useContext, useEffect, useMemo, useState, type ReactNode } from 'react'
import { api, isApiError } from '@/lib/api'
import { useI18n } from '@/i18n'
import { isLang, type Lang } from '@/i18n/define'
import { clearChatDrafts } from '@/lib/chat-drafts'
import { rememberLogin } from '@/lib/returning'
import { announceAccount, onAccountAnnounced } from '@/lib/signed-in-account'
import type { Me, Roles } from '@/lib/types'

const LOGIN_PICK_KEY = 'lang-picked-before-login'
const LOGIN_PICK_TTL_MS = 10 * 60_000

type LoginPick = { lang: Lang; at: number }

function readLoginPick(): LoginPick | null {
  try {
    const raw = sessionStorage.getItem(LOGIN_PICK_KEY)
    const pick = raw ? (JSON.parse(raw) as Partial<LoginPick>) : null
    if (!pick || typeof pick.at !== 'number' || !isLang(pick.lang)) return null
    return { lang: pick.lang, at: pick.at }
  } catch {
    return null
  }
}

export function rememberLoginPick(lang: Lang) {
  try {
    sessionStorage.setItem(LOGIN_PICK_KEY, JSON.stringify({ lang, at: Date.now() }))
  } catch {
    // sessionStorage 不可用（隱私模式等）：退回以帳號語言為準
  }
}

function clearLoginPick() {
  try {
    sessionStorage.removeItem(LOGIN_PICK_KEY)
  } catch {
  }
}

function clearStaleLoginPick(before: number) {
  const current = readLoginPick()
  if (!current || current.at < before) clearLoginPick()
}

function takeLoginPick(): Lang | null {
  const pick = readLoginPick()
  clearLoginPick()
  return pick && Date.now() - pick.at <= LOGIN_PICK_TTL_MS ? pick.lang : null
}

type AuthState =
  | { status: 'loading' }
  | { status: 'anon' }
  | { status: 'error' }
  | { status: 'disabled' }
  | { status: 'maintenance' }
  /** 另一個分頁改用別的帳號登入，這個分頁的 `me` 已不是 cookie 對應的帳號 */
  | { status: 'switched'; me: Me }
  | { status: 'authed'; me: Me }

type AuthValue = AuthState & {
  refresh: (signal?: AbortSignal) => Promise<void>
  update: (me: Me) => void
  logout: () => Promise<void>
}

const AuthContext = createContext<AuthValue | null>(null)

export function useAccountLanguage() {
  const auth = useAuth()
  return auth.status === 'authed' ? auth.me.language : undefined
}

export function AuthProvider({ children }: { children: ReactNode }) {
  const [state, setState] = useState<AuthState>({ status: 'loading' })
  const { setLang } = useI18n()

  const refresh = useCallback(async (signal?: AbortSignal) => {
    const started = Date.now()
    try {
      let me = await api.get<Me>('/api/me', signal)
      if (signal?.aborted) return
      const pick = takeLoginPick()
      if (pick && pick !== me.language) {
        try {
          me = await api.patch<Me>('/api/me', { language: pick })
        } catch {
        }
      }
      if (signal?.aborted) return
      setLang(me.language)
      rememberLogin()
      clearChatDrafts(me.id)
      announceAccount(me.id)
      setState({ status: 'authed', me })
    } catch (e) {
      if (signal?.aborted) return
      if (isApiError(e) && e.status === 401) {
        clearStaleLoginPick(started)
        setState({ status: 'anon' })
      }
      else if (isApiError(e) && e.code === 'account_disabled') setState({ status: 'disabled' })
      else if (isApiError(e) && e.code === 'maintenance') setState({ status: 'maintenance' })
      else setState({ status: 'error' })
    }
  }, [setLang])

  useEffect(() => {
    void refresh()
  }, [refresh])

  useEffect(() => onAccountAnnounced((id) => {
    setState((current) => {
      if (current.status !== 'authed' && current.status !== 'switched') return current
      const status = current.me.id === id ? 'authed' : 'switched'
      return status === current.status ? current : { status, me: current.me }
    })
  }), [])

  const logout = useCallback(async () => {
    try {
      await api.post('/api/auth/logout')
    } finally {
      clearLoginPick()
      clearChatDrafts()
      setState({ status: 'anon' })
    }
  }, [])

  const update = useCallback((me: Me) => setState({ status: 'authed', me }), [])

  const value = useMemo<AuthValue>(() => ({ ...state, refresh, update, logout }), [state, refresh, update, logout])
  return <AuthContext.Provider value={value}>{children}</AuthContext.Provider>
}

export function useAuth(): AuthValue {
  const ctx = useContext(AuthContext)
  if (!ctx) throw new Error('useAuth must be used inside <AuthProvider>')
  return ctx
}

export function useMe(): Me {
  const auth = useAuth()
  if (auth.status !== 'authed') throw new Error('useMe requires an authenticated user')
  return auth.me
}

export function hasAnyRole(r: Roles): boolean {
  return r.admin || r.teacher || r.student
}
