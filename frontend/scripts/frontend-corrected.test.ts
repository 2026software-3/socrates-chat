import { spawnSync } from 'node:child_process'
import { copyFileSync, cpSync, mkdirSync, mkdtempSync, rmSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { dirname, join } from 'node:path'
import { afterAll, beforeAll, describe, expect, it } from 'vitest'

const frontend = join(import.meta.dirname, '..')
const page = 'src/features/demo/page.tsx'

/** 每條規則：糾正前的寫法要被擋下，糾正後的寫法要通過。path 省略時是一般頁面。 */
const cases: { rule: string; name: string; bad?: string; good?: string; path?: string }[] = [
  { rule: 'button-type', name: 'native', bad: '<button onClick={f}>x</button>', good: '<button type="button" onClick={f}>x</button>' },
  { rule: 'button-type', name: 'spread', good: '<button {...props}>x</button>' },
  {
    rule: 'button-type',
    name: 'ui-button',
    path: 'src/app/page.tsx',
    bad: "import { Button as B } from '@/components/ui/button'\nexport const x = <B onClick={f}>x</B>",
    good: "import { Button as B } from '@/components/ui/button'\nexport const x = <><B type=\"submit\">x</B><B asChild><a href=\"/\">x</a></B></>",
  },
  {
    rule: 'button-type',
    name: 'vedute-button',
    good: "import { Button } from '@/components/vedute/button'\nexport const x = <Button onClick={f}>x</Button>",
  },
  { rule: 'native-file-input', name: 'visible', bad: '<input type="file" onChange={f} />', good: '<input type="file" className="sr-only" onChange={f} />' },
  { rule: 'native-file-input', name: 'component', bad: "import { Input } from '@/components/vedute/input'\nexport const x = <Input type={'file'} className=\"sr-only\" />", good: "import { Input } from '@/components/vedute/input'\nexport const x = <Input type=\"text\" />" },
  { rule: 'no-inner-html', name: 'assign', bad: 'export const x = (e: Element, s: string) => { e.innerHTML = s }', good: 'export const x = (e: Element, s: string) => { e.textContent = s }' },
  { rule: 'no-inner-html', name: 'insert', bad: "export const x = (e: Element, s: string) => e.insertAdjacentHTML('beforeend', s)", good: 'export const x = (e: Element, s: string) => e.append(s)' },
  { rule: 'no-inner-html', name: 'react', bad: '<div dangerouslySetInnerHTML={{ __html: s }} />', good: '<div>{s}</div>' },
  {
    rule: 'copied-after-write',
    name: 'helper',
    bad: 'export function copy() { setCopiedCount(n); return copyToClipboard(text) }',
    good: 'export function copy() { return copyToClipboard(text, () => setCopiedCount(n)) }',
  },
  {
    rule: 'copied-after-write',
    name: 'clipboard',
    bad: 'export function copy() { navigator.clipboard.writeText(text); setIsCopied(true) }',
    good: 'export async function copy() { setIsCopied(false); await navigator.clipboard.writeText(text); setIsCopied(true) }',
  },
  {
    rule: 'greek-decoration',
    name: 'class',
    bad: '<span className="vedute-colophon-greek">{school} · 2026</span>',
    good: '<span aria-hidden="true" className="vedute-colophon-greek">{school} · 2026</span>',
  },
  { rule: 'greek-decoration', name: 'text', bad: '<p>ΑΓΟΡΑ</p>', good: '<div aria-hidden><p>ΑΓΟΡΑ</p></div>' },
  { rule: 'greek-decoration', name: 'label', bad: '<nav aria-label="ΑΓΟΡΑ" />', good: "<nav aria-label={t('shell.nav')} />" },
  {
    rule: 'shared-toast',
    name: 'sonner',
    bad: "import { toast } from 'sonner'\nexport const x = () => toast('done')",
    good: "import { useToast } from '@/components/vedute/toast-context'\nexport const useX = () => useToast()",
  },
  { rule: 'shared-toast', name: 'dynamic', bad: "export const x = () => import('sonner')" },
  {
    rule: 'screenshot-helper',
    name: 'e2e',
    path: 'tests/e2e/demo.spec.ts',
    bad: "await expect(page).toHaveScreenshot('a.png')",
    good: "await expectScreenshot(page, 'a.png')",
  },
]

const file = (kind: string, index: number, path = page) => path.replace(/([^/]+)$/, `${kind}-${index}-$1`)
let fixture: string
let reported: Map<string, Set<string>>

beforeAll(() => {
  fixture = mkdtempSync(join(tmpdir(), 'socrates-frontend-corrected-'))
  copyFileSync(join(frontend, '.oxlintrc.json'), join(fixture, '.oxlintrc.json'))
  cpSync(join(frontend, 'scripts/frontend-lint'), join(fixture, 'scripts/frontend-lint'), { recursive: true })
  writeFileSync(join(fixture, 'scripts/frontend-lint/legacy.json'), '{}')
  cases.forEach(({ bad, good, path }, index) => {
    for (const [kind, source] of Object.entries({ bad, good })) {
      if (source === undefined) continue
      const target = join(fixture, file(kind, index, path))
      mkdirSync(dirname(target), { recursive: true })
      writeFileSync(target, source.startsWith('<') ? `export const x = ${source}\n` : `${source}\n`)
    }
  })
  const result = spawnSync(
    process.execPath,
    [join(frontend, 'node_modules/oxlint/bin/oxlint'), '--threads=1', '--format=json', '.'],
    { cwd: fixture, encoding: 'utf8' },
  )
  if (result.error) throw result.error
  const { diagnostics } = JSON.parse(result.stdout) as { diagnostics: { code?: string; message: string; filename: string }[] }
  reported = new Map()
  for (const { code, message, filename } of diagnostics) {
    const rule = /^frontend\((.+)\)$/.exec(code ?? '')?.[1] ?? message
    reported.set(filename, (reported.get(filename) ?? new Set()).add(rule))
  }
})

afterAll(() => rmSync(fixture, { recursive: true, force: true }))

describe('frontend patterns corrected in review', () => {
  cases.forEach(({ rule, name, bad, good, path }, index) => {
    it(`${rule}: ${name}`, () => {
      if (bad !== undefined) expect([...(reported.get(file('bad', index, path)) ?? [])]).toEqual([rule])
      if (good !== undefined) expect([...(reported.get(file('good', index, path)) ?? [])]).toEqual([])
    })
  })
})
