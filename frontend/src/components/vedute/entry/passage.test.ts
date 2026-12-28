import { afterEach, describe, expect, it } from 'vitest'
import { arrive, leave, type Print } from './passage'

const print = (): Print => ({
  flying: { picture: document.createElement('canvas'), left: 0, top: 0, width: 100, height: 100 },
  ring: { x: 50, y: 50, r: 50, rim: 6 },
  map: { x: 50, y: 50, width: 80, height: 50 },
})

function entry() {
  const root = document.createElement('main')
  root.innerHTML = '<div class="entry-login"><input id="secret" class="vedute-password" type="text"></div>'
  root.querySelector('input')!.value = 'synthetic'
  document.body.append(root)
  return root
}

const layer = () => document.querySelector<HTMLElement>('.entry-passage')

afterEach(() => {
  leave(null, null)
  arrive(null)
  document.body.replaceChildren()
})

describe('登入後的轉場', () => {
  it('留下的畫面讀屏與鍵盤都碰不到，也不帶密碼與重複的 id', () => {
    leave(entry(), print())
    expect(layer()).toHaveAttribute('aria-hidden', 'true')
    expect(layer()!.inert).toBe(true)
    expect(layer()!.querySelector('[id]')).toBeNull()
    expect(layer()!.querySelector('input')).toHaveValue('•'.repeat('synthetic'.length))
    expect(layer()!.querySelector('input')).toHaveAttribute('type', 'password')
  })

  it('沒有地圖可用時不留畫面，仍把焦點交給主內容', () => {
    const main = document.createElement('main')
    main.tabIndex = -1
    document.body.append(main)
    leave(entry(), null)
    expect(layer()).toBeNull()
    arrive(main)
    expect(main).toHaveFocus()
  })

  it('內頁沒有平面圖可以落腳時，立刻收掉', () => {
    leave(entry(), print())
    arrive(null)
    expect(layer()).toBeNull()
  })

  it('不是剛登入時，不搶走焦點', () => {
    const main = document.createElement('main')
    main.tabIndex = -1
    document.body.append(main)
    arrive(main)
    expect(main).not.toHaveFocus()
  })
})
