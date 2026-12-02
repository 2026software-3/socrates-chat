/** 與 backend/examples/e2e_server.rs 的種子資料一致；密碼公開，只存在於可丟棄的 E2E 資料庫。 */
export const PASSWORD = 'e2e-fullstack-pw'
export const ACCOUNTS = {
  student: '10000000A',
  teacher: 'teacher@e2e.test',
  admin: 'admin@e2e.test',
} as const
export const STUDENT_NAME = '測試學生'
export const CLASSROOM ='E2E 教室'
export const ACTIVITY = 'E2E 電車難題'
/** 假 AI 固定的回覆（backend/examples/e2e_server.rs 的 AI_REPLY）。 */
export const AI_REPLY = '你為什麼認為這樣做是對的？'
