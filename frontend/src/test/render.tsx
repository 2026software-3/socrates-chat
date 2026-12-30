import { render, screen } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { http, HttpResponse } from 'msw'
import type { ReactElement } from 'react'
import { createMemoryRouter, RouterProvider } from 'react-router'
import { AppRoutes } from '@/app/routes'
import { ToastScope } from '@/app/toast-scope'
import { AuthProvider } from '@/auth/auth-context'
import { TooltipProvider } from '@/components/ui/tooltip'
import { AiJobsProvider } from '@/lib/ai-jobs'
import { I18nProvider } from '@/i18n'
import type { Lang } from '@/i18n/define'
import type { Me, Roles } from '@/lib/types'
import { server } from '@/test/server'

const NO_ROLES: Roles = { admin: false, teacher: false, student: false }

export function makeMe(roles: Partial<Roles> = {}, overrides: Partial<Me> = {}): Me {
  const r = { ...NO_ROLES, ...roles }
  return {
    id: '00000000-0000-4000-8000-000000000001',
    email: 'user@example.com',
    display_name: 'Test User',
    language: 'zh-TW',
    is_admin: r.admin,
    must_change_password: false,
    can_change_password: true,
    roles: r,
    classrooms: [],
    ...overrides,
  }
}

export function apiError(status: number, code: string, requestId = 'req-test-1') {
  return HttpResponse.json({ error: { code, request_id: requestId } }, { status })
}

/** 路由之前就回應的拒絕（限流、忙碌、登入失效）：契約沒有逐一記在每個端點上，所以不宣告為 JSON，略過對照 */
export function gatewayError(status: number, code: string) {
  return new HttpResponse(JSON.stringify({ error: { code, request_id: 'req-test-1' } }), { status })
}

export function pageOf<T>(items: T[], nextCursor: string | null = null, extra: object = {}) {
  return HttpResponse.json({ items, next_cursor: nextCursor, ...extra })
}

export function mockMe(me: Me | null) {
  server.use(http.get('/api/me', () => (me ? HttpResponse.json(me) : apiError(401, 'unauthorized'))))
}

type Options = { route?: string; lang?: Lang }

/** 通知的字卡；同一句話另外有一份只給報讀，用 `getByText` 會找到兩個。 */
export const findToast = (text: string | RegExp) => screen.findByText(text, { selector: '.vedute-toast p' })

export function renderApp(ui: ReactElement | null = null, { route = '/', lang = 'zh-TW' }: Options = {}) {
  // 測試環境不會觸發 animationend；和 Playwright 一樣減少動態，換下一則通知時舊的才會直接離開
  const { happyDOM } = window as unknown as { happyDOM: { settings: { device: { prefersReducedMotion: string } } } }
  happyDOM.settings.device.prefersReducedMotion = 'reduce'
  const router = createMemoryRouter([{ path: '*', element: ui ?? <AppRoutes /> }], { initialEntries: [route] })
  const view = render(
    <I18nProvider initial={lang}>
      <AuthProvider>
        <TooltipProvider>
          <ToastScope>
            <AiJobsProvider>
              <RouterProvider router={router} />
            </AiJobsProvider>
          </ToastScope>
        </TooltipProvider>
      </AuthProvider>
    </I18nProvider>,
  )
  return { ...view, router }
}

/** 打開列或卡片右側的「更多」選單（Vedute MoreMenu），再選其中一項。 */
export async function chooseMenuItem(trigger: HTMLElement, item: string | RegExp) {
  await userEvent.click(trigger)
  await userEvent.click(await screen.findByRole('menuitem', { name: item }))
}
