const PREFIX = 'chat-draft:'
const keyOf = (userId: string, conversationId: string) => `${PREFIX}${userId}:${conversationId}`

/** 還沒送出的回答只存在這台裝置，鍵值帶使用者 ID：共用電腦換人登入時看不到別人的。 */
export function readChatDraft(userId: string, conversationId: string): string {
  try {
    return localStorage.getItem(keyOf(userId, conversationId)) ?? ''
  } catch {
    return ''
  }
}

export function saveChatDraft(userId: string, conversationId: string, text: string) {
  try {
    if (text.trim()) localStorage.setItem(keyOf(userId, conversationId), text)
    else localStorage.removeItem(keyOf(userId, conversationId))
  } catch {
    // localStorage 不可用（隱私模式、空間已滿）：草稿只留在這次頁面內
  }
}

/** 刪掉這台裝置上的草稿；給 keepUserId 時保留那位使用者自己的。 */
export function clearChatDrafts(keepUserId?: string) {
  try {
    for (const key of Object.keys(localStorage)) {
      if (!key.startsWith(PREFIX)) continue
      if (keepUserId === undefined || !key.startsWith(keyOf(keepUserId, ''))) localStorage.removeItem(key)
    }
  } catch {
    // localStorage 不可用：沒有草稿可刪
  }
}
