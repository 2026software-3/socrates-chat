export const TRANSCRIPT_SCENARIO = 'e2e-transcript-scenario'
export const TRANSCRIPT_ID = '00000000-0000-4000-8000-000000000241'
export const TRANSCRIPT_TITLE = '合成討論：怎麼判斷公平？'
export const TRANSCRIPT_END = '2026-11-01T09:00:00Z'
export const TRANSCRIPT_MESSAGES = [
  '如果相同的規則帶來不同結果，該如何判斷它是否公平？',
  '我會先看規則是否同樣適用於所有人。\n\n接著比較不同情境下的結果：' + 'ConsiderEachPerspective'.repeat(4) + '。\n\n最後，我會檢查有沒有人根本無法使用這個規則。',
  '如果有人一開始便處於不利條件，你會怎麼調整你的判準？',
  '我會先聽取當事人的經驗，再決定需要調整規則還是提供額外的協助。',
] as const
