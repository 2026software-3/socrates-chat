import { describe, expect, it } from 'vitest'
import { makeMessage } from './test-data'
import { toThreadMessages } from './saved-thread'

describe('toThreadMessages', () => {
  it.each(['student', 'ai'] as const)('keeps the saved %s text exactly as written', (role) => {
    // 超出範圍的數字代碼曾讓整場對話打不開（#1357）
    const content = '&amp; &lt;b&gt; &#9999999; &#x110000;'
    const [message] = toThreadMessages({ messages: [makeMessage({ role, content })] })
    expect(message!.content).toEqual([{ type: 'text', text: content }])
  })
})
