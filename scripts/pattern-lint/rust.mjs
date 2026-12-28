// Rust 原始碼的粗略切分：分出註解、字串與括號範圍。

const blank = (text) => text.replace(/[^\n]/g, ' ')

/**
 * 找出註解與字串字面值。回傳：
 * - code：註解與字串內容都換成空白，長度與換行不變（配對括號、找語法用）
 * - strings：[{ start, end, text }]，start 是開頭引號的位置
 */
export function tokenize(source) {
  const strings = []
  let code = ''
  let last = 0
  const pattern =
    /\/\/[^\n]*|\/\*[\s\S]*?\*\/|\b(?:b|c)?r(#*)"[\s\S]*?"\1|\b[bc]?"(?:\\[\s\S]|[^"\\])*"|"(?:\\[\s\S]|[^"\\])*"|'(?:\\(?:u\{[^}]*\}|x..|.)|[^'\\\n])'/g
  for (const m of source.matchAll(pattern)) {
    const start = m.index
    const end = start + m[0].length
    code += source.slice(last, start)
    const open = m[0].indexOf('"')
    if (m[0].startsWith('/') || open === -1) {
      code += blank(m[0])
    } else {
      const close = m[0].lastIndexOf('"')
      strings.push({ start, end, text: m[0].slice(open + 1, close) })
      code += m[0].slice(0, open + 1) + blank(m[0].slice(open + 1, close)) + m[0].slice(close)
    }
    last = end
  }
  return { code: code + source.slice(last), strings }
}

const CLOSING = { '(': ')', '[': ']', '{': '}' }

/** code[open] 是左括號，回傳配對右括號的位置；沒有配對就回傳結尾。 */
export function matching(code, open) {
  const left = code[open]
  const right = CLOSING[left]
  let depth = 0
  for (let i = open; i < code.length; i++) {
    if (code[i] === left) depth++
    else if (code[i] === right && --depth === 0) return i
  }
  return code.length
}

/** 每個函式的參數與本體範圍：[{ params: [start, end], body: [start, end] }]。 */
export function functions(code) {
  const found = []
  for (const m of code.matchAll(/\bfn\s+\w+\s*(?:<[^(]*>)?\s*\(/g)) {
    const open = m.index + m[0].length - 1
    const close = matching(code, open)
    const next = code.slice(close).search(/[{;]/)
    if (next === -1 || code[close + next] === ';') continue
    const body = close + next
    found.push({ params: [open, close], body: [body, matching(code, body)] })
  }
  return found
}

/** 依最外層的逗號切開，例如 SELECT 的欄位或 tuple 型別。 */
export function splitTopLevel(text) {
  const parts = ['']
  let depth = 0
  for (const ch of text) {
    if ('([{<'.includes(ch)) depth++
    else if (')]}>'.includes(ch)) depth--
    if (ch === ',' && depth === 0) parts.push('')
    else parts[parts.length - 1] += ch
  }
  return parts.map((part) => part.trim()).filter(Boolean)
}
