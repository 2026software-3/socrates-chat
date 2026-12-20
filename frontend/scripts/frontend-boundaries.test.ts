import { spawnSync } from 'node:child_process'
import { copyFileSync, cpSync, existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { dirname, join } from 'node:path'
import { afterEach, beforeEach, describe, expect, it } from 'vitest'

const frontend = join(import.meta.dirname, '..')
let fixture: string

beforeEach(() => {
  fixture = mkdtempSync(join(tmpdir(), 'socrates-frontend-lint-'))
  copyFileSync(join(frontend, '.oxlintrc.json'), join(fixture, '.oxlintrc.json'))
  cpSync(join(frontend, 'scripts/frontend-lint'), join(fixture, 'scripts/frontend-lint'), { recursive: true })
  writeFileSync(join(fixture, 'scripts/frontend-lint/legacy.json'), '{}')
})

afterEach(() => rmSync(fixture, { recursive: true, force: true }))

function lint(path: string, source: string) {
  const file = join(fixture, path)
  mkdirSync(dirname(file), { recursive: true })
  writeFileSync(file, source)
  const binary = join(frontend, 'node_modules/oxlint/bin/oxlint')
  const result = spawnSync(process.execPath, [binary, '--threads=1', path], {
    cwd: fixture,
    encoding: 'utf8',
  })
  if (result.error) throw result.error
  return { status: result.status, output: result.stdout + result.stderr }
}

describe('frontend lint boundaries', () => {
  it('guides features toward shared effects, timers and requests', () => {
    const { status, output } = lint('src/features/demo/new.ts', `
      import { useEffect as sync } from 'react'
      export function useExample() { sync(() => {}, []) }
      window.setTimeout(() => {}, 100)
      globalThis['fetch']('/api/demo')
      fetch('/api/demo')
    `)
    expect(status).toBe(1)
    expect(output).toContain('useServerResource')
    expect(output).toContain('useInterval')
    expect(output.match(/Use src\/lib\/api/g)).toHaveLength(2)
  })

  it('blocks UI primitives and cross-feature imports through aliases and relative paths', () => {
    const { status, output } = lint('src/features/demo/sub/new.ts', `
      export { Button } from '@/components/ui/button'
      export { example } from '../../other/example'
      export const load = () => import('@/features/elsewhere/example')
      export type Other = import('../../type-owner/example').Other
    `)
    expect(status).toBe(1)
    expect(output).toContain('components/vedute')
    expect(output).toContain('compose the features in src/app')
    expect(output).toContain('src/features/other/example')
    expect(output).toContain('src/features/elsewhere/example')
    expect(output).toContain('src/features/type-owner/example')
  })

  it('permits a listed import once without exempting the whole file', () => {
    const path = 'src/features/demo/page.tsx'
    writeFileSync(join(fixture, 'scripts/frontend-lint/legacy.json'), JSON.stringify({
      [path]: { 'src/features/other/shared': 1 },
    }))
    const oldImport = "export { A } from '@/features/other/shared'"
    const newImport = "export { B } from '../other/shared'"
    expect(lint(path, oldImport).status).toBe(0)
    const { status, output } = lint(path, `${oldImport}
${newImport}`)
    expect(status).toBe(1)
    expect(output).toContain('compose the features in src/app')
  })

  it('asks to shrink legacy entries that allow more than the file uses', () => {
    const path = 'src/features/demo/page.tsx'
    writeFileSync(join(fixture, 'scripts/frontend-lint/legacy.json'), JSON.stringify({
      [path]: { 'src/features/other/shared': 2, 'setTimeout': 1 },
    }))
    const { status, output } = lint(path, "export { A } from '@/features/other/shared'")
    expect(status).toBe(1)
    expect(output).toContain('legacy.json allows 2 for src/features/other/shared but the file has 1')
    expect(output).toContain('legacy.json allows 1 for setTimeout but the file has 0')
  })

  it('lists only legacy files that exist', () => {
    const legacy = JSON.parse(readFileSync(join(frontend, 'scripts/frontend-lint/legacy.json'), 'utf8')) as Record<string, unknown>
    expect(Object.keys(legacy).filter((file) => !existsSync(join(frontend, file)))).toEqual([])
  })

  it('leaves React effects and test timers available outside production features', () => {
    const source = `
      import { useEffect } from 'react'
      export function useExample() { useEffect(() => {}, []) }
      setTimeout(() => {}, 100)
    `
    expect(lint('src/lib/local.ts', source).status).toBe(0)
    expect(lint('src/features/demo/new.test.ts', source).status).toBe(0)
  })

  it('blocks upward dependencies and allows same-feature and downward dependencies', () => {
    expect(lint('src/lib/new.ts', `export { Example } from '../features/demo/example'`).status).toBe(1)
    expect(lint('src/features/demo/new.ts', `
      export { local } from '@/features/demo/local'
      export { api } from '../../lib/api'
      export { Button } from '@/components/vedute/button'
    `).status).toBe(0)
  })
})
