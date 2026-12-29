import assert from 'node:assert/strict'
import { spawnSync } from 'node:child_process'
import { appendFileSync, cpSync, mkdirSync, mkdtempSync, rmSync, symlinkSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { dirname, join } from 'node:path'
import { test } from 'node:test'
import { fileURLToPath } from 'node:url'

const root = join(dirname(fileURLToPath(import.meta.url)), '..', '..')

test('手改文件時 --check 失敗，並說明該改哪個檔案', (t) => {
  const copy = mkdtempSync(join(tmpdir(), 'socrates-figma-map-'))
  t.after(() => rmSync(copy, { recursive: true, force: true }))
  cpSync(join(root, 'scripts', 'figma-map'), join(copy, 'scripts', 'figma-map'), { recursive: true })
  symlinkSync(join(root, 'frontend'), join(copy, 'frontend'))
  mkdirSync(join(copy, 'docs', 'design'), { recursive: true })
  const run = (...args) => spawnSync(process.execPath, [join(copy, 'scripts', 'figma-map', 'build.mjs'), ...args], { encoding: 'utf8' })

  assert.equal(run().status, 0)
  assert.equal(run('--check').status, 0)

  appendFileSync(join(copy, 'docs', 'design', 'figma-map.md'), '手改\n')
  const { status, stderr } = run('--check')
  assert.equal(status, 1)
  assert.match(stderr, /不要手改/)
  assert.match(stderr, /scripts\/figma-map\/screens\.mjs/)
  assert.match(stderr, /scripts\/figma-map\/frames\//)
  assert.match(stderr, /執行 node scripts\/figma-map\/build\.mjs/)
})
