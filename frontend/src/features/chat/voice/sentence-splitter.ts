export type SentenceSplitter = (text: string, final: boolean) => string[]

export function createSentenceSplitter(lang: string): SentenceSplitter {
  const segmenter = typeof Intl.Segmenter === 'function' ? new Intl.Segmenter(lang, { granularity: 'sentence' }) : undefined
  let consumed = 0
  return (text, final) => {
    const rest = text.slice(consumed)
    const segments = segmenter ? Array.from(segmenter.segment(rest), (s) => s.segment) : [rest]
    const ready = final ? segments : segments.slice(0, -1)
    consumed += ready.reduce((sum, s) => sum + s.length, 0)
    return ready.map((s) => s.trim()).filter(Boolean)
  }
}
