import { describe, expect, it } from 'vitest'
import { decodeHtmlEntities } from './html-decode'

describe('decodeHtmlEntities', () => {
  it('decodes decimal and hexadecimal entities like &#10; and &#x0A;', () => {
    expect(decodeHtmlEntities('Hello&#10;World')).toBe('Hello\nWorld')
    expect(decodeHtmlEntities('Hello&#x0A;World')).toBe('Hello\nWorld')
    expect(decodeHtmlEntities('Line 1&#32;Line 2')).toBe('Line 1 Line 2')
  })

  it('decodes common named entities', () => {
    expect(decodeHtmlEntities('A &amp; B')).toBe('A & B')
    expect(decodeHtmlEntities('&lt;div&gt;')).toBe('<div>')
  })

  it('leaves plain text untouched', () => {
    expect(decodeHtmlEntities('普通文字')).toBe('普通文字')
  })
})
