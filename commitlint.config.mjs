export default {
  extends: ['@commitlint/config-conventional'],
  // 預設的 Merge pull request／Merge branch／Revert 等仍然照樣略過。
  ignores: [
    // GitHub CodeQL autofix 自動產生的提交，沒有 type
    (message) => message.startsWith('Potential fix for pull request finding'),
    // 以前在 deploy 分支上手動合併留下的 `merge: ...`
    (message) => /^merge: /.test(message),
  ],
  rules: {
    'subject-case': [0],
    'body-max-line-length': [0],
    'footer-max-line-length': [0],
  },
};
