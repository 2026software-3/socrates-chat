export default {
  extends: ['@commitlint/config-conventional'],
  // 不是人寫的、或只是留在 deploy 分支歷史裡的訊息，不該讓檢查失敗（見 .github/scripts/commitlint-config.test.sh）。
  // 預設的 Merge pull request／Merge branch／Revert 等仍然照樣略過。
  ignores: [
    // GitHub CodeQL autofix 自動產生的提交，沒有 type
    (message) => message.startsWith('Potential fix for pull request finding'),
    // 以前在 deploy 分支上手動合併留下的 `merge: ...`
    (message) => /^merge: /.test(message),
  ],
  rules: {
    // Descriptions mix Chinese and English and often start with proper nouns (Google, OpenAI, API),
    // so the default "no sentence-case subject" rule gives false positives.
    'subject-case': [0],
    // Conventional Commits 規格沒有行長限制；中文長句、網址、dependabot 的內文都會超過 100 字。
    'body-max-line-length': [0],
    'footer-max-line-length': [0],
  },
};
