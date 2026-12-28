export const LABEL_LINE_HEIGHT = 15

/**
 * 頂點標籤最多兩行。只留前 7 個字時，「允許AI協助發…」「允許AI生成核…」「允許AI僅用於…」這類同開頭的維度
 * 看不出差別（staging 2026-12-08）；完整名稱仍在下方清單。有空格的語言依詞換行，其他依字數。
 */
export function labelLines(name: string): string[] {
  const glyphs = Array.from(name.trim())
  const spaced = /\s/.test(name.trim())
  const width = spaced ? 16 : 8
  const lines: string[] = []
  if (spaced) {
    let line = ''
    for (const word of name.trim().split(/\s+/)) {
      const next = line ? `${line} ${word}` : word
      if (line && Array.from(next).length > width) {
        lines.push(line)
        line = word
      } else {
        line = next
      }
    }
    if (line) lines.push(line)
  } else {
    for (let i = 0; i < glyphs.length; i += width) lines.push(glyphs.slice(i, i + width).join(''))
  }
  const [first, secondLine, third] = lines
  if (first === undefined || secondLine === undefined || third === undefined) return lines
  const second = Array.from(secondLine)
  return [first, `${second.slice(0, Math.max(1, width - 1)).join('')}…`]
}
