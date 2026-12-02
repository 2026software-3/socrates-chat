import { randomUUID } from 'node:crypto'
import { defineConfig, devices } from '@playwright/test'

/**
 * 跨前後端 E2E：瀏覽器 → Vite dev server（/api 代理）→ 真的 Rust 後端 → 真的 PostgreSQL。
 * 與 playwright.config.ts（Vite＋MSW 假後端，管點擊、截圖、axe）互補，不重複它的工作：
 * 只跑 Chromium、單一寬度、不比截圖；只驗「前後端接在一起之後」的流程。
 *
 * 後端是 backend/examples/e2e_server.rs：真的 router 與資料庫，Google 身分與 AI 換成假的，啟動時種好合成帳號。
 * 需要一個可丟棄的空 PostgreSQL（E2E_DATABASE_URL）；怎麼跑見 frontend/README.md「真後端 E2E」。
 */
const WEB_PORT = 5175
const API_PORT = 3100
const WEB = `http://127.0.0.1:${WEB_PORT}`
const API = `http://127.0.0.1:${API_PORT}`
const CI = !!process.env.CI

// 測試帳號的密碼每次執行隨機產生，不寫進原始碼。設在 process.env：webServer 與 worker 都繼承得到，
// 且 worker 重新載入這份設定時不會再覆蓋（??=）。
const e2ePassword = (process.env.E2E_PASSWORD ??= randomUUID())

const databaseUrl = process.env.E2E_DATABASE_URL
if (!databaseUrl) {
  throw new Error('設定 E2E_DATABASE_URL 指向一個可丟棄的空 PostgreSQL（例如 postgres://socrates:socrates@127.0.0.1:5432/e2e）')
}

export default defineConfig({
  testDir: './tests/fullstack',
  outputDir: './test-results-fullstack',
  // 所有測試共用同一個資料庫與種子資料：一次一個，順序固定
  fullyParallel: false,
  workers: 1,
  forbidOnly: CI,
  retries: CI ? 1 : 0,
  reporter: CI ? [['github'], ['html', { open: 'never', outputFolder: 'playwright-report-fullstack' }]] : [['list']],
  use: {
    baseURL: WEB,
    locale: 'zh-TW',
    timezoneId: 'Asia/Taipei',
    trace: 'retain-on-failure',
    screenshot: 'only-on-failure',
  },
  projects: [{ name: 'chromium', use: { ...devices['Desktop Chrome'], viewport: { width: 1280, height: 800 } } }],
  webServer: [
    {
      // 第一次要編譯後端，給足時間；種子在監聽之前完成，/health 通了就代表資料備好
      command: 'cargo run --locked --example e2e_server',
      cwd: '../backend',
      url: `${API}/health`,
      timeout: 15 * 60_000,
      reuseExistingServer: false,
      stdout: 'pipe',
      stderr: 'pipe',
      env: {
        DATABASE_URL: databaseUrl,
        LISTEN_ADDR: `127.0.0.1:${API_PORT}`,
        // 要與瀏覽器的 Origin 一致，後端用它檢查 CSRF
        APP_BASE_URL: WEB,
        E2E_PASSWORD: e2ePassword,
        COOKIE_SECURE: 'false',
        GOOGLE_CLIENT_ID: 'e2e-client',
        GOOGLE_CLIENT_SECRET: 'e2e-secret',
        OPENAI_MODEL: 'e2e-model',
        RUST_LOG: 'warn',
      },
    },
    {
      // 一般模式（不是 --mode e2e）：不載入 MSW，/api 轉給上面的後端
      command: `npx vite --port ${WEB_PORT} --strictPort --host 127.0.0.1`,
      url: WEB,
      timeout: 60_000,
      reuseExistingServer: false,
      env: { API_PROXY_TARGET: API },
    },
  ],
})
