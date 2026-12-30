import { errorText, type useT } from '@/i18n'
import { isApiError } from '@/lib/api'

/** 操作失敗的通知文字。伺服器或網路問題才附錯誤代碼，方便回報；預期中的 4xx 不顯示。 */
export function operationErrorText(t: ReturnType<typeof useT>, err: unknown) {
  const code = isApiError(err) && err.status >= 500 && err.requestId ? ` ${t('common.requestId', { id: err.requestId })}` : ''
  return `${errorText(t, err)}${code}`
}
