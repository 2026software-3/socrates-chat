import path from 'node:path'
import tailwindcss from '@tailwindcss/vite'
import react from '@vitejs/plugin-react'
import { readFileSync } from 'node:fs'
import { createRequire } from 'node:module'
import type { Plugin } from 'vite'
import { defineConfig } from 'vitest/config'

/**
 * 直接讀 node_modules 裡的檔案，版本永遠與 msw 套件一致。
 */
function mswServiceWorker(): Plugin {
  const file = createRequire(import.meta.url).resolve('msw/mockServiceWorker.js')
  return {
    name: 'msw-service-worker',
    apply: 'serve',
    configureServer(server) {
      server.middlewares.use('/mockServiceWorker.js', (_req, res) => {
        res.setHeader('Content-Type', 'text/javascript')
        res.end(readFileSync(file))
      })
    },
  }
}

// Inspect the actual production chunks, including lazy imports with hashed filenames.
function excludeDesignPages(): Plugin {
  return {
    name: 'assert-no-design-pages',
    apply: 'build',
    generateBundle(_, bundle) {
      for (const output of Object.values(bundle)) {
        if (output.type !== 'chunk') continue
        if (output.code.includes('/__design') || output.moduleIds.some((id) => id.includes('/src/design/'))) {
          this.error(`Development design page included in ${output.fileName}`)
        }
      }
    },
  }
}

const PURE_NODE_TESTS = [
  'scripts/design-lint.test.ts',
  'scripts/frontend-boundaries.test.ts',
  'scripts/frontend-corrected.test.ts',
  'src/components/vedute/companion/model.test.ts',
  'src/components/vedute/entry/scene.test.ts',
  'src/components/vedute/scales.test.ts',
  'src/features/admin/metrics-model.test.ts',
  'src/features/admin/trace-model.test.ts',
  'src/features/books/book-works.test.ts',
  'src/features/chat/pick-guiding-question.test.ts',
  'src/features/chat/stance-labels.test.ts',
  'src/features/chat/voice/audio/barge-in.test.ts',
  'src/features/chat/voice/audio/frame-capture.test.ts',
  'src/features/chat/voice/audio/microphone.test.ts',
  'src/features/chat/voice/audio/playback-queue.test.ts',
  'src/features/chat/voice/audio/speech-detector.test.ts',
  'src/features/chat/voice/realtime/pcm-player.test.ts',
  'src/features/chat/voice/realtime/pcm.test.ts',
  'src/features/chat/voice/realtime/voice-turn.test.ts',
  'src/features/chat/voice/sentence-splitter.test.ts',
  'src/i18n/i18n.test.ts',
  'src/lib/browser-translator.test.ts',
  'src/lib/poll-store.test.ts',
  'src/styles/contrast.test.ts',
  'src/styles/tokens.test.ts',
]

// https://vite.dev/config/
export default defineConfig(({ mode }) => ({
  plugins: [react(), tailwindcss(), excludeDesignPages(), mode === 'e2e' && mswServiceWorker()],
  resolve: {
    alias: { '@': path.resolve(import.meta.dirname, './src') },
  },
  server: {
    // 真後端 E2E（playwright.fullstack.config.ts）用 API_PROXY_TARGET 指向它自己的後端
    proxy: { '/api': { target: process.env.API_PROXY_TARGET ?? 'http://127.0.0.1:3000', ws: true } },
  },
  test: {
    projects: [
      {
        extends: true,
        test: {
          name: 'unit',
          environment: 'node',
          pool: 'threads',
          isolate: false,
          setupFiles: [],
          include: PURE_NODE_TESTS,
        },
      },
      {
        extends: true,
        test: {
          name: 'ui',
          environment: 'happy-dom',
          pool: 'threads',
          isolate: true,
          setupFiles: ['./src/test/setup.ts'],
          include: ['src/**/*.test.{ts,tsx}'],
          exclude: PURE_NODE_TESTS,
        },
      },
    ],
    globals: true,
    css: false,
    // 要比 testing-library 的 asyncUtilTimeout（src/test/setup.ts，5 秒）長，否則等不到就先被單一測試逾時截斷
    testTimeout: 15_000,
    env: { TZ: 'UTC' },
  },
}))
