/** 與 backend/examples/e2e_server.rs 的種子資料一致。密碼不寫死：playwright.fullstack.config.ts 每次執行隨機產生並放進 E2E_PASSWORD。 */
const password = process.env.E2E_PASSWORD
if (!password) throw new Error('E2E_PASSWORD 未設定：請用 npm run test:e2e:fullstack（由 playwright.fullstack.config.ts 設定）')
export const PASSWORD = password
export const ACCOUNTS = {
  student: '10000000A',
  teacher: 'teacher@e2e.test',
  admin: 'admin@e2e.test',
} as const
export const STUDENT_NAME = '測試學生'
export const CLASSROOM = 'E2E 教室'
export const ACTIVITY = 'E2E 電車難題'
/** 假 AI 固定的回覆（backend/examples/e2e_server.rs 的 AI_REPLY）。 */
export const AI_REPLY = '你為什麼認為這樣做是對的？'
