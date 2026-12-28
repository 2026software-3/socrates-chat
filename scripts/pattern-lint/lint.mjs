#!/usr/bin/env node
//   node scripts/pattern-lint/lint.mjs                   檢查（CI 用）
//   node scripts/pattern-lint/lint.mjs --update-baseline 修掉既有違規後，把它從基準檔移除

import { execFileSync } from 'node:child_process'
import { readFileSync, writeFileSync } from 'node:fs'
import { dirname, join } from 'node:path'
import { fileURLToPath } from 'node:url'
import { testRegions } from '../test-flake-lint/lint.mjs'
import { REPO_RULES, RULES } from './rules.mjs'

const HERE = dirname(fileURLToPath(import.meta.url))
const ROOT = join(HERE, '..', '..')
const BASELINE = join(HERE, 'baseline.txt')
const TEST_RULES = new Set(['secret-in-assert', 'why-not-comment'])

/** 該行尾端或上一行的 `pattern-ok(<rule>): <理由>`；理由必填。 */
function allowed(lines, index, rule) {
  const marker = new RegExp(`(?://|#|--).*\\bpattern-ok\\(${rule}\\):\\s*\\S`)
  return marker.test(lines[index]) || (/^\s*(?:\/\/|#|--)/.test(lines[index - 1] ?? '') && marker.test(lines[index - 1]))
}

/** 掃一份檔案，回傳 [{ file, rule, line, text }]。 */
export function scan(file, source) {
  const lines = source.split('\n')
  const tests = file.startsWith('backend/src/') ? testRegions(source).inline : []
  const found = []
  for (const [rule, { applies, check }] of Object.entries(RULES)) {
    if (!applies(file)) continue
    for (const at of check(source, file)) {
      const index = source.slice(0, at).split('\n').length - 1
      const inTests = tests.some(([start, end]) => index >= start && index <= end)
      if ((inTests && !TEST_RULES.has(rule)) || allowed(lines, index, rule)) continue
      found.push({ file, rule, line: index + 1, text: lines[index].trim() })
    }
  }
  return found
}

/** 檢查全部檔案。files 是相對路徑，read 回傳文字內容（二進位檔回傳 undefined）。 */
export function checkRepository(files, read) {
  const found = []
  for (const file of files) {
    if (!Object.values(RULES).some(({ applies }) => applies(file))) continue
    found.push(...scan(file, read(file) ?? ''))
  }
  for (const [rule, { check }] of Object.entries(REPO_RULES)) {
    for (const hit of check(files, read)) found.push({ rule, ...hit })
  }
  return found
}

const key = ({ file, rule, text }) => `${file}\t${rule}\t${text}`

/** 和基準檔比對：多出來的是新違規，少掉的要從基準檔移除。 */
export function compare(found, baseline) {
  const remaining = [...baseline]
  const added = found.filter((hit) => {
    const at = remaining.indexOf(key(hit))
    if (at !== -1) remaining.splice(at, 1)
    return at === -1
  })
  return { added, stale: remaining }
}

function trackedFiles() {
  const options = { cwd: ROOT, encoding: 'utf8', maxBuffer: 64 * 1024 * 1024 }
  const list = (...args) => execFileSync('git', ['ls-files', '-z', ...args], options).split('\0').filter(Boolean)
  const deleted = new Set(list('--deleted'))
  return [...new Set(list('--cached', '--others', '--exclude-standard'))].filter((file) => !deleted.has(file))
}

function readText(file) {
  const content = readFileSync(join(ROOT, file))
  return content.includes(0) ? undefined : content.toString('utf8')
}

function main() {
  const baseline = readFileSync(BASELINE, 'utf8').split('\n').filter((line) => line && !line.startsWith('#'))
  const files = trackedFiles()
  const { added, stale } = compare(checkRepository(files, readText), baseline)
  const update = process.argv.includes('--update-baseline')
  if (update && stale.length) {
    const kept = [...baseline]
    for (const line of stale) kept.splice(kept.indexOf(line), 1)
    const header = readFileSync(BASELINE, 'utf8').split('\n').filter((line) => line.startsWith('#'))
    writeFileSync(BASELINE, [...header, ...kept, ''].join('\n'))
    console.log(`基準檔移除 ${stale.length} 項，剩 ${kept.length} 項`)
  }
  for (const hit of added) {
    const { why, from } = RULES[hit.rule] ?? REPO_RULES[hit.rule]
    console.error(`${hit.file}:${hit.line}: [${hit.rule}] ${why}（${from}）\n    ${hit.text}`)
  }
  if (added.length) console.error('\n確定這裡不適用時，在該行或上一行加註解 `pattern-ok(<規則>): <理由>`（理由必填）。')
  if (!update) for (const line of stale) console.error(`基準檔的項目已經修掉，請執行 --update-baseline 移除：${line}`)
  if (added.length || (stale.length && !update)) process.exitCode = 1
  else console.log(`寫法檢查通過（${files.length} 個檔案）`)
}

if (process.argv[1] === fileURLToPath(import.meta.url)) main()
