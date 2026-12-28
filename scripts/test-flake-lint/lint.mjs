#!/usr/bin/env node
//   node scripts/test-flake-lint/lint.mjs                   檢查（CI 用）
//   node scripts/test-flake-lint/lint.mjs --update-baseline 把目前的違規寫進基準檔

import { existsSync, readdirSync, readFileSync, writeFileSync } from 'node:fs'
import { dirname, join, relative } from 'node:path'
import { fileURLToPath } from 'node:url'

const HERE = dirname(fileURLToPath(import.meta.url))
const ROOT = join(HERE, '..', '..')
const TESTS_DIR = 'backend/tests'
const SRC_DIR = 'backend/src'
const BASELINE = join(HERE, 'baseline.txt')

const SLEEP_MS_THRESHOLD = 100
const SHORT_TIMEOUT_MS = 1000
const SHORT_POLL_MS = 5000

export const RULES = {
  'thread-sleep': {
    why: '用真實時間的 thread::sleep 判斷結果，機器一卡就失敗。注入時鐘，或把時間拉長到不受排程影響，或改成輪詢實際狀態。',
  },
  'long-sleep': {
    why: `固定睡 ${SLEEP_MS_THRESHOLD}ms 以上再斷言，等於賭背景工作在這段時間內做完。改成輪詢實際結果（有上限、逾時要 panic），或等明確的事件。`,
  },
  elapsed: {
    why: '用真實耗時做斷言（elapsed），負載高時會超標。上限要留足餘裕，或改成驗證行為而不是時間。',
  },
  'short-timeout': {
    why: `測試裡不到 ${SHORT_TIMEOUT_MS / 1000} 秒的 Duration（逾時、期限）在 CI 開覆蓋率等慢機器上會誤判成失敗。預期成功的路徑用寬鬆的逾時（數秒以上）；只用在「預期逾時」的失敗路徑時，加 flaky-ok 寫明理由。`,
  },
  'short-poll': {
    why: `輪詢總共等不到 ${SHORT_POLL_MS / 1000} 秒就放棄，CI 忙的時候會誤判成失敗。把次數調高（條件一成立就會離開迴圈，平常不會變慢）。`,
  },
  'pool-acquire-count': {
    why: '數連線池被取用的次數，背景任務（如 request_stats）也會取用，計數會被污染。重複量測取最小值，或改驗行為。',
  },
}

const FLAKY_OK = /flaky-ok:\s*(\S.*)$/

function isComment(line) {
  return /^\s*\/\//.test(line)
}

function allowed(lines, index) {
  const same = FLAKY_OK.exec(lines[index])
  if (same && same[1].trim().length > 0) return true
  const above = lines[index - 1]
  if (above !== undefined && isComment(above)) {
    const match = FLAKY_OK.exec(above)
    return Boolean(match && match[1].trim().length > 0)
  }
  return false
}

function sleepMillis(line) {
  if (!/\bsleep\(/.test(line)) return null
  const millis = /Duration::from_millis\(\s*(\d[\d_]*)\s*\)/.exec(line)
  if (millis) return Number(millis[1].replaceAll('_', ''))
  if (/Duration::from_secs(_f(32|64))?\(/.test(line)) return Infinity
  return null
}

/** 一行裡最短的 Duration 字面值（毫秒）；沒有就回傳 null。sleep 與 interval 交給睡眠規則，不在這裡算。 */
function shortestDurationMillis(line, previous = '') {
  if (/\b(sleep|interval|interval_at)\(/.test(line)) return null
  // 只看逾時、期限，以及具名的 Duration 常數（例如 `const SHORT: Duration = ...`）；
  // 假服務的延遲、冷卻時間、量測值不是逾時，不在這條規則的範圍
  // 多行呼叫：上一行以 `timeout(`、`deadline(` 開頭的呼叫結尾，這一行就是它的參數
  const argumentOfTimeout = /(timeout|deadline)\w*\(\s*$/i.test(previous)
  if (!argumentOfTimeout && !/timeout|deadline/i.test(line) && !/^\s*(?:pub(?:\([^)]*\))?\s+)?(?:const|static)\s+\w+\s*:\s*(?:std::time::)?Duration\b/.test(line)) {
    return null
  }
  const values = []
  for (const m of line.matchAll(/Duration::from_millis\(\s*(\d[\d_]*)\s*\)/g)) values.push(Number(m[1].replaceAll('_', '')))
  for (const m of line.matchAll(/Duration::from_(micros|nanos)\(\s*\d[\d_]*\s*\)/g)) values.push(0)
  for (const m of line.matchAll(/Duration::from_secs_f(?:32|64)\(\s*(\d[\d_]*(?:\.\d+)?)\s*\)/g)) {
    values.push(Number(m[1].replaceAll('_', '')) * 1000)
  }
  return values.length ? Math.min(...values) : null
}

/** `for _ in 0..N` 迴圈裡每次睡 M 毫秒時，最久會等多少毫秒；不是這種輪詢就回傳 null。 */
function pollMillis(lines, index) {
  const loop = /^(\s*)for\s+_\w*\s+in\s+0\.\.(=?)(\d[\d_]*)\s*\{/.exec(lines[index])
  if (!loop) return null
  const end = lines.findIndex((line, i) => i > index && line.startsWith(`${loop[1]}}`))
  const interval = lines
    .slice(index + 1, end)
    .map((line) => (isComment(line) || /\bthread::sleep\(/.test(line) ? null : sleepMillis(line)))
    .find((millis) => millis !== null)
  return interval === undefined ? null : (Number(loop[3].replaceAll('_', '')) + (loop[2] ? 1 : 0)) * interval
}

/** 掃一份原始碼，回傳 [{rule, line, text}]。ranges 是要掃的行（0 起算、含頭尾）；不給就掃整份。 */
export function scan(source, ranges = null) {
  const lines = source.split('\n')
  const found = []
  const inRange = (index) => ranges === null || ranges.some(([start, end]) => index >= start && index <= end)
  lines.forEach((line, index) => {
    if (!inRange(index) || isComment(line)) return
    const rules = []
    if (/\bthread::sleep\(/.test(line)) rules.push('thread-sleep')
    const millis = sleepMillis(line)
    if (!/\bthread::sleep\(/.test(line) && millis !== null && millis >= SLEEP_MS_THRESHOLD) {
      rules.push('long-sleep')
    }
    if (/\.elapsed\(\)/.test(line)) rules.push('elapsed')
    if (/\bbefore_acquire\(/.test(line)) rules.push('pool-acquire-count')
    const shortest = shortestDurationMillis(line, lines[index - 1] ?? '')
    if (shortest !== null && shortest < SHORT_TIMEOUT_MS) rules.push('short-timeout')
    const poll = pollMillis(lines, index)
    if (poll !== null && poll < SHORT_POLL_MS) rules.push('short-poll')
    if (rules.length === 0 || allowed(lines, index)) return
    for (const rule of rules) found.push({ rule, line: index + 1, text: line.trim() })
  })
  return found
}

function rustFiles(dir) {
  const files = []
  for (const entry of readdirSync(dir, { withFileTypes: true })) {
    const path = join(dir, entry.name)
    if (entry.isDirectory()) files.push(...rustFiles(path))
    else if (entry.name.endsWith('.rs')) files.push(path)
  }
  return files.sort()
}

const key = (file, rule, text) => `${file}\t${rule}\t${text}`

/** 去掉字串、字元字面值與行尾註解，只留下算括號用的程式碼（粗略，夠用來找測試模組的範圍）。 */
function codeOnly(line) {
  return line
    .replace(/"(?:\\.|[^"\\])*"/g, '""')
    .replace(/'(?:\\.|[^'\\])'/g, "''")
    .replace(/\/\/.*$/, '')
}

/**
 * 找出一份 backend/src 原始碼裡的測試程式：
 * - inline：`#[cfg(test)] mod x { ... }` 區塊的行範圍（0 起算、含頭尾）
 * - external：`#[cfg(test)] mod x;` 宣告的子模組名稱（內容在另一個檔案）
 */
export function testRegions(source) {
  const lines = source.split('\n')
  const inline = []
  const external = []
  for (let i = 0; i < lines.length; i++) {
    if (isComment(lines[i]) || !/#\[cfg\(test\)\]/.test(lines[i])) continue
    let j = i
    let decl = codeOnly(lines[i]).replace(/#\[cfg\(test\)\]/, '')
    while (!/\S/.test(decl) && j + 1 < lines.length) decl = codeOnly(lines[++j])
    const ext = /^\s*(?:pub(?:\([^)]*\))?\s+)?mod\s+(\w+)\s*;/.exec(decl)
    if (ext) {
      external.push(ext[1])
      continue
    }
    if (!/^\s*(?:pub(?:\([^)]*\))?\s+)?mod\s+\w+\s*\{/.test(decl)) continue
    let depth = 0
    for (let k = j; k < lines.length; k++) {
      const code = codeOnly(lines[k])
      depth += (code.match(/\{/g) ?? []).length - (code.match(/\}/g) ?? []).length
      if (depth <= 0 && k > j) {
        inline.push([i, k])
        i = k
        break
      }
      if (depth <= 0 && k === j && code.includes('}')) {
        inline.push([i, k])
        break
      }
    }
  }
  return { inline, external }
}

/** `mod name;` 宣告的檔案：lib.rs、main.rs、mod.rs 在同一層，其他檔案在同名資料夾下。 */
function moduleFiles(declaringPath, name) {
  const base = declaringPath.split(/[\\/]/).pop()
  const dir = ['lib.rs', 'main.rs', 'mod.rs'].includes(base) ? dirname(declaringPath) : declaringPath.slice(0, -3)
  return [join(dir, `${name}.rs`), join(dir, name, 'mod.rs')].filter((p) => existsSync(p))
}

/** backend/src 裡的測試程式：[{path, ranges}]，ranges 為 null 表示整份都是測試。 */
function srcTestCode(root) {
  const dir = join(root, SRC_DIR)
  if (!existsSync(dir)) return []
  const whole = new Set()
  const partial = []
  const queue = []
  for (const path of rustFiles(dir)) {
    const { inline, external } = testRegions(readFileSync(path, 'utf8'))
    if (inline.length) partial.push({ path, ranges: inline })
    for (const name of external) queue.push(...moduleFiles(path, name))
  }
  // 測試模組檔案底下再宣告的子模組（不論有沒有 cfg(test)）也都是測試程式
  while (queue.length) {
    const path = queue.pop()
    if (whole.has(path)) continue
    whole.add(path)
    for (const m of readFileSync(path, 'utf8').matchAll(/^\s*(?:pub(?:\([^)]*\))?\s+)?mod\s+(\w+)\s*;/gm)) {
      queue.push(...moduleFiles(path, m[1]))
    }
  }
  return [
    ...[...whole].map((path) => ({ path, ranges: null })),
    ...partial.filter((p) => !whole.has(p.path)),
  ].sort((a, b) => a.path.localeCompare(b.path))
}

/** 掃 backend/tests 與 backend/src 裡的測試程式，和基準檔比對。baseline 是基準檔的各行。 */
export function check(root, baseline) {
  const found = []
  const targets = []
  const dir = join(root, TESTS_DIR)
  if (existsSync(dir)) for (const path of rustFiles(dir)) targets.push({ path, ranges: null })
  targets.push(...srcTestCode(root))
  for (const { path, ranges } of targets) {
    const file = relative(root, path).split('\\').join('/')
    for (const f of scan(readFileSync(path, 'utf8'), ranges)) found.push({ file, ...f })
  }
  const remaining = new Map()
  for (const line of baseline) remaining.set(line, (remaining.get(line) ?? 0) + 1)
  const newFindings = []
  for (const f of found) {
    const k = key(f.file, f.rule, f.text)
    const left = remaining.get(k) ?? 0
    if (left > 0) remaining.set(k, left - 1)
    else newFindings.push(f)
  }
  const stale = []
  for (const [k, count] of remaining) for (let i = 0; i < count; i++) stale.push(k)
  return { found, newFindings, stale }
}

function readBaseline() {
  if (!existsSync(BASELINE)) return []
  return readFileSync(BASELINE, 'utf8')
    .split('\n')
    .filter((line) => line.length > 0 && !line.startsWith('#'))
}

function main() {
  const update = process.argv.includes('--update-baseline')
  const { found, newFindings, stale } = check(ROOT, update ? [] : readBaseline())
  if (update) {
    const body = found.map((f) => key(f.file, f.rule, f.text)).sort()
    const header =
      '# 後端測試偶發失敗寫法的歷史違規（file<TAB>rule<TAB>該行內容）。只能減少，不要新增。\n' +
      '# 修掉一項後執行 node scripts/test-flake-lint/lint.mjs --update-baseline 重新產生。\n'
    writeFileSync(BASELINE, header + body.join('\n') + (body.length ? '\n' : ''))
    console.log(`基準檔已更新：${body.length} 項`)
    return
  }
  let failed = false
  for (const f of newFindings) {
    failed = true
    console.error(`${f.file}:${f.line}: [${f.rule}] ${RULES[f.rule].why}\n    ${f.text}`)
  }
  if (newFindings.length > 0) {
    console.error(
      '\n改寫成不依賴時間的寫法；確定沒問題才在該行或上一行加 `// flaky-ok: <理由>`（理由必填）。\n',
    )
  }
  for (const k of stale) {
    failed = true
    const [file, rule, text] = k.split('\t')
    console.error(`${file}: 基準檔裡的 [${rule}] 已不存在，請執行 --update-baseline 移除：${text}`)
  }
  if (failed) process.exit(1)
  console.log(`測試偶發寫法檢查通過（基準檔 ${readBaseline().length} 項）`)
}

if (process.argv[1] === fileURLToPath(import.meta.url)) main()
