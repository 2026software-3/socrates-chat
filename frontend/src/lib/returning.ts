const KEY = 'logged-in-before'

/** 這台裝置登入過：下次打開入口直接顯示登入表單。只記有沒有，不記是誰。 */
export function rememberLogin() {
  try {
    localStorage.setItem(KEY, '1')
  } catch {
    // localStorage 不可用（隱私模式等）：下次從頭看入口
  }
}

export function hasLoggedInBefore() {
  try {
    return localStorage.getItem(KEY) !== null
  } catch {
    return false
  }
}
