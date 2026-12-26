/// <reference types="node" />

import { readFileSync } from 'node:fs'
import { resolve } from 'node:path'
import { describe, expect, it } from 'vitest'
import '@/i18n/staff'
import { dictionaries } from '@/i18n'

const read = (file: string) => readFileSync(resolve(process.cwd(), 'src', file), 'utf8')

describe('UI font subset', () => {
  it('is declared after the full font, so its characters win', () => {
    const index = read('index.css')
    expect(index.indexOf('ui-font.css')).toBeGreaterThan(index.indexOf('@fontsource-variable/noto-serif-tc'))
  })

  // 缺的字會改下載原本的整片切片，畫面不會錯，所以容許新文案帶進少量新字
  it('covers the interface text (otherwise run: uv run scripts/ui-font/build.py)', () => {
    const covered = [...read('styles/ui-font.css').matchAll(/U\+([0-9A-F]+)(?:-([0-9A-F]+))?/g)].map(
      ([, from, to]) => [parseInt(from!, 16), parseInt(to ?? from!, 16)] as const,
    )
    const used = new Set(Object.values(dictionaries['zh-TW']).join(''))
    const missing = [...used].filter((char) => {
      const code = char.codePointAt(0)!
      return code > 0x2e7f && !covered.some(([from, to]) => from <= code && code <= to)
    })
    expect(missing.length, missing.join('')).toBeLessThanOrEqual(20)
  })
})
