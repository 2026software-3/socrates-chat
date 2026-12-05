/** 這個檔案不能 import msw：Playwright 在 Node 端也會讀它。 */
export type E2eRole = 'student' | 'teacher' | 'admin'

export const E2E_ACCOUNTS: Record<E2eRole, string> = {
  student: 'student@example.com',
  teacher: 'teacher@example.com',
  admin: 'admin@example.com',
}

export const E2E_PASSWORD = 'e2e-password'

export const E2E_SESSION_KEY = 'e2e-session-role'
