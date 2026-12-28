/// <reference types="node" />

import { existsSync, readFileSync } from 'node:fs'
import { dirname, relative, resolve } from 'node:path'
import { describe, expect, it } from 'vitest'
import { staffBundles } from '@/i18n/staff'

const src = resolve(process.cwd(), 'src')

function resolveModule(from: string, specifier: string): string | undefined {
  const base = specifier.startsWith('@/')
    ? resolve(src, specifier.slice(2))
    : specifier.startsWith('.')
      ? resolve(dirname(from), specifier)
      : undefined
  if (!base) return undefined
  return [base, `${base}.ts`, `${base}.tsx`, `${base}/index.ts`, `${base}/index.tsx`].find(
    (path) => /\.tsx?$/.test(path) && existsSync(path),
  )
}

/** 從進入點沿著靜態 import 走到的所有原始檔；動態 `import()` 與 `import type` 不算。 */
function staticallyLoaded(entries: string[]): Map<string, string> {
  const files = new Map<string, string>()
  const queue = entries.map((entry) => resolve(src, entry))
  for (let file = queue.pop(); file; file = queue.pop()) {
    if (files.has(file)) continue
    const code = readFileSync(file, 'utf8')
    files.set(file, code)
    const imports = code.matchAll(/^(?:import|export)\s+(?!type\b)(?:[^'";]*?\sfrom\s+)?['"]([^'"]+)['"]/gm)
    for (const [, specifier] of imports) {
      const next = resolveModule(file, specifier!)
      if (next) queue.push(next)
    }
  }
  return files
}

describe('messages available before the staff pages load', () => {
  // 學生會載入的兩個 chunk：主程式與對話頁
  const loaded = staticallyLoaded(['main.tsx', 'features/chat/conversation-page.tsx'])
  const names = [...loaded.keys()].map((file) => relative(src, file).replaceAll('\\', '/'))

  it('follows the import graph into the app', () => {
    expect(names).toContain('app/routes.tsx')
    expect(names).toContain('features/admin/index.tsx')
    expect(names).toContain('features/chat/conversation-view.tsx')
  })

  it('keeps staff-only messages out of the first download', () => {
    expect(names).not.toContain('i18n/staff.ts')
    expect(names.filter((name) => /^features\/(admin|books|classrooms|keys|teacher)\/messages\.ts$/.test(name))).toEqual([])
  })

  it('only uses messages that are already loaded (move the key to staff-shell.messages.ts otherwise)', () => {
    const staffKeys = new Set(staffBundles.flatMap((bundle) => Object.keys(bundle['zh-TW'])))
    const missing = [...loaded].flatMap(([file, code]) =>
      [...code.matchAll(/['"]([a-zA-Z]+(?:\.\w+)+)['"]/g)]
        .filter(([, key]) => staffKeys.has(key!))
        .map(([, key]) => `${relative(src, file)}: ${key}`),
    )
    expect(missing).toEqual([])
  })

  it('builds no staff message key from a template', () => {
    const prefixes = new Set(staffBundles.flatMap((bundle) => Object.keys(bundle['zh-TW']).map((key) => key.split('.')[0]!)))
    const built = [...loaded].flatMap(([file, code]) =>
      [...code.matchAll(/`([a-zA-Z]+)\.[\w.]*\$\{/g)]
        .filter(([, prefix]) => prefixes.has(prefix!))
        .map(([text]) => `${relative(src, file)}: ${text}`),
    )
    expect(built).toEqual([])
  })
})
