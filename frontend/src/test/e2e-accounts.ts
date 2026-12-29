/** 這個檔案不能 import msw：Playwright 在 Node 端也會讀它。 */
export type E2eRole = 'student' | 'teacher' | 'admin'

export const E2E_ACCOUNTS: Record<E2eRole, string> = {
  student: 'student@example.com',
  teacher: 'teacher@example.com',
  admin: 'admin@example.com',
}

export const E2E_PASSWORD = 'e2e-password'

export const E2E_SESSION_KEY = 'e2e-session-role'

export const E2E_EMAIL_WITHOUT_DISPLAY_NAME_KEY = 'e2e-email-without-display-name'

/** localStorage 有這個 key 時，登入中的帳號要先改密碼；值是目前的臨時密碼，改成功後移除。 */
export const E2E_TEMP_PASSWORD_KEY = 'e2e-temp-password'

/** localStorage 有這個 key 時，登入中的帳號進不了系統；值是原因，移除後恢復正常。 */
export const E2E_ACCOUNT_BLOCK_KEY = 'e2e-account-block'
export type E2eAccountBlock = 'pending' | 'disabled' | 'maintenance'
