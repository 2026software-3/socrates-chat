export function decodeHtmlEntities(text: string): string {
  if (!text || (!text.includes('&') && !text.includes('&#'))) return text
  return text.replace(/&#x([0-9a-fA-F]+);|&#([0-9]+);|&([a-zA-Z0-9#]+);/g, (match, hex, dec, name) => {
    if (hex) {
      const code = parseInt(hex, 16)
      return !isNaN(code) ? String.fromCodePoint(code) : match
    }
    if (dec) {
      const code = parseInt(dec, 10)
      return !isNaN(code) ? String.fromCodePoint(code) : match
    }
    if (name) {
      switch (name.toLowerCase()) {
        case 'amp': return '&'
        case 'lt': return '<'
        case 'gt': return '>'
        case 'quot': return '"'
        case 'apos': return "'"
        case 'nbsp': return '\u00A0'
        case 'ndash': return '–'
        case 'mdash': return '—'
        case 'copy': return '©'
        case 'reg': return '®'
        case 'trade': return '™'
        default: return match
      }
    }
    return match
  })
}
