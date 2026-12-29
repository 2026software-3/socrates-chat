const KEY = 'signed-in-account'

/** 同一個瀏覽器的分頁共用登入 cookie：告訴其他分頁現在是哪個帳號。寫入後立刻移除，不在裝置上留下是誰。 */
export function announceAccount(id: string) {
  try {
    localStorage.setItem(KEY, id)
    localStorage.removeItem(KEY)
  } catch {
    // localStorage 不可用（隱私模式等）：其他分頁不會收到通知
  }
}

/** 其他分頁登入或載入時收到它的帳號 id；瀏覽器不會把 storage 事件發給寫入的分頁自己。 */
export function onAccountAnnounced(listener: (id: string) => void): () => void {
  const onStorage = (event: StorageEvent) => {
    if (event.key === KEY && event.newValue !== null) listener(event.newValue)
  }
  window.addEventListener('storage', onStorage)
  return () => window.removeEventListener('storage', onStorage)
}
