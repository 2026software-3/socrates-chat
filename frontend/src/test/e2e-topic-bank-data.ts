export const TOPIC_BANK_SCENARIO = 'e2e-topic-bank'
export const RELEASE_TOPIC_BANK_READ = 'e2e-topic-bank-release-read'
export const TOPIC_BANK_RETRY_READY = 'e2e-topic-bank-retry-ready'
export const LONG_TOPIC_TITLE = '如果一項決定能幫助許多人，我們應該如何衡量它對少數人的影響？ ConsideraciónDeResponsabilidadSinInterrupciones'
export const TOPIC_TITLES = [
  '公平與正義', '自由與責任', LONG_TOPIC_TITLE, '我們如何理解善意？', '可以用結果判斷行為嗎？',
  '承諾在什麼情況下可以改變？', '誰應該分擔共同的責任？', '規則與例外', '選擇與理由', '有不同意見時如何合作？',
  '共同生活與尊重', '何謂公正的程序？',
]

/** 引導問題加上兩種譯文，表單一定比視窗高。 */
export const LONG_FORM_QUESTIONS = Array.from({ length: 5 }, (_, i) => `第 ${i + 1} 個引導問題：當公平與效率互相衝突時，我們應該依據什麼理由做決定？`)
