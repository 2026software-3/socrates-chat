import { createContext, useCallback, useContext, useEffect, useMemo, useRef, useState, type ReactNode } from 'react'
import { ANSWER_LIMIT_MS, api, ApiError, isApiError } from '@/lib/api'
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
  /** `switched`：另一個分頁改用別的帳號登入，這個分頁的 `me` 已不是 cookie 對應的帳號 */
  | { status: 'authed'; me: Me; switched?: boolean }

type AuthValue = AuthState & {
  /** 讀不到帳號時不會拋出，而是回傳原因 */
  refresh: (signal?: AbortSignal) => Promise<unknown>
  update: (me: Me) => void
  /** 伺服器沒有確認登出時拋出原因，登入狀態不變 */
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
  const heard = useRef<string | null>(null)
  const latestCheck = useRef(0)

  /** 通知可能比實際的登入晚到（另一個分頁載入到一半），所以以 cookie 現在對應的帳號為準。 */
  const checkAccount = useCallback(async (mine: string, announced: string) => {
    const check = ++latestCheck.current
    let current = announced
    try {
      current = (await api.get<Me>('/api/me')).id
    } catch (e) {
      if (isApiError(e) && e.status === 401) return
    }
    if (check !== latestCheck.current) return
    if (current === mine && announced !== mine) announceAccount(mine)
    setState((state) => state.status === 'authed' && state.me.id === mine
      ? { ...state, switched: current !== mine }
      : state)
  }, [])

  const refresh = useCallback(async (signal?: AbortSignal) => {
    const started = Date.now()
    heard.current = null
    try {
      let me = await api.get<Me>('/api/me', signal)
      if (signal?.aborted) return signal.reason
      const pick = takeLoginPick()
      if (pick && pick !== me.language) {
        try {
          me = await api.patch<Me>('/api/me', { language: pick })
        } catch {
        }
      }
      if (signal?.aborted) return signal.reason
      setLang(me.language)
      rememberLogin()
      announceAccount(me.id)
      clearChatDrafts(me.id)
      setState({ status: 'authed', me })
      if (heard.current !== null && heard.current !== me.id) void checkAccount(me.id, heard.current)
    } catch (e) {
      if (signal?.aborted) return e
      if (isApiError(e) && e.status === 401) {
        clearStaleLoginPick(started)
        setState({ status: 'anon' })
      }
      else if (isApiError(e) && e.code === 'account_disabled') setState({ status: 'disabled' })
      else if (isApiError(e) && e.code === 'maintenance') setState({ status: 'maintenance' })
      else setState({ status: 'error' })
      return e
    }
  }, [setLang, checkAccount])

  useEffect(() => {
    void refresh()
  }, [refresh])

  const signedInId = state.status === 'authed' ? state.me.id : null
  const switched = state.status === 'authed' && state.switched === true
  useEffect(() => onAccountAnnounced((id) => {
    heard.current = id
    if (signedInId !== null && (switched || id !== signedInId)) void checkAccount(signedInId, id)
  }), [signedInId, switched, checkAccount])

  const leaving = useRef<Promise<void> | null>(null)
  const logout = useCallback(() => {
    leaving.current ??= signOut().finally(() => { leaving.current = null })
    return leaving.current

    async function signOut() {
      const limit = AbortSignal.timeout(ANSWER_LIMIT_MS)
      try {
        await api.post('/api/auth/logout', undefined, limit)
      } catch (e) {
        if (limit.aborted) throw new ApiError(0, 'network', '')
        if (!isApiError(e) || e.status !== 401) throw e // 401：登入早已失效，等於已登出
      }
      clearLoginPick()
      clearChatDrafts()
      setState({ status: 'anon' })
    }
  }, [])

  const update = useCallback((me: Me) => setState((state) =>
    state.status === 'authed' && state.me.id !== me.id ? { ...state, switched: true } : { ...state, status: 'authed', me }), [])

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
