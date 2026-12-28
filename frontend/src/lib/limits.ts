/**
 * 輸入上限（docs/specs/decisions.md S-22）。數字要和後端相同，
 * `limits.test.ts` 會拿 API 契約快照的 maxLength、maximum 比對。
 */
export const LIMITS = {
  personName: 50,
  title: 100,
  yearLabel: 30,
  description: 2000,
  guidingQuestion: 200,
  announcement: 300,
  complaint: 2000,
  message: 4000,
  email: 254,
  search: 100,
  taskGoal: 100,
  activeDaysGoal: 7,
  taskReward: 10_000,
  partPrice: 10_000,
  importStudents: 500,
} as const

/** 譯文上限是原文上限的幾倍。 */
export const TRANSLATION_FACTOR = 2

/** 與後端一樣以 Unicode 字元計（emoji 算 1，不是 `string.length` 的 2），去頭尾空白後再算。 */
export const charCount = (value: string) => Array.from(value.trim()).length

/** `saved` 是已存的值：沒改動就不檢查，上限訂定之前的長內容仍能修改其他欄位。 */
export const overLimit = (value: string, limit: number, saved?: string) =>
  charCount(value) > limit && value.trim() !== saved?.trim()

/** 題目譯文的上限；原文本身超過上限（舊資料）時以實際長度計算，與後端相同。 */
export const translationLimit = (key: string, source: string) =>
  Math.max(key === 'title' ? LIMITS.title : LIMITS.guidingQuestion, charCount(source)) * TRANSLATION_FACTOR
