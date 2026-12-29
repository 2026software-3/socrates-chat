import { StrictMode } from 'react'
import { createRoot } from 'react-dom/client'
import './index.css'
import App from './App.tsx'
import { I18nProvider } from './i18n'

async function startMockBackend() {
  if (import.meta.env.MODE !== 'e2e') return
  const { startWorker } = await import('@/test/browser')
  await startWorker()
}

async function mount() {
  const root = createRoot(document.getElementById('root')!)
  if (import.meta.env.DEV && window.location.pathname === '/__design') {
    const { DesignOverview } = await import('@/design/overview')
    root.render(<StrictMode><I18nProvider initial="zh-TW"><DesignOverview /></I18nProvider></StrictMode>)
    return
  }

  if (import.meta.env.DEV && window.location.pathname === '/__design/companion') {
    const { CompanionWorkbench } = await import('@/design/companion-workbench')
    root.render(<StrictMode><I18nProvider><CompanionWorkbench /></I18nProvider></StrictMode>)
    return
  }

  if (import.meta.env.DEV && window.location.pathname === '/__design/motion') {
    const { MotionStudy } = await import('@/design/motion/motion-study')
    root.render(<StrictMode><I18nProvider initial="zh-TW"><MotionStudy /></I18nProvider></StrictMode>)
    return
  }

  await startMockBackend()
  root.render(<StrictMode><App /></StrictMode>)
}

void mount()
