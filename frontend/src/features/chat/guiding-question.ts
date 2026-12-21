export function pickGuidingQuestion(conversationId: string, questions: string[]): string | null {
  if (questions.length === 0) return null
  let h = 2166136261
  for (let i = 0; i < conversationId.length; i++) {
    h ^= conversationId.charCodeAt(i)
    h = Math.imul(h, 16777619)
  }
  return questions[(h >>> 0) % questions.length] ?? null
}
