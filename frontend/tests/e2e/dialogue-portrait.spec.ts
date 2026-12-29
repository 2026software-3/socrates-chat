import { expect, expectNoA11yViolations, test } from './fixtures'

test.beforeEach(async ({ loginAs }) => loginAs('student'))

// Software rendering stalls the page for seconds, so only these tests turn it on; the other pages show the default picture.
test.use({ launchOptions: { args: ['--enable-unsafe-swiftshader'] } })

test.describe('dialogue portrait', () => {
  test('only desktop loads the active outfit and renders a still', async ({ page }, info) => {
    const requests: string[] = []
    page.on('request', request => {
      const path = new URL(request.url()).pathname
      // The home page after login reads the outfit for the avatar and may still be doing so.
      if (!new URL(page.url()).pathname.startsWith('/conversations/')) return
      if (path === '/api/outfits' || path.includes('/companion/view.') || path.includes('/three.')) requests.push(path)
    })
    await page.evaluate(() => sessionStorage.setItem('socrates:e2e-student-shop', 'ready'))
    await page.goto('/conversations/dialogue-normal')
    const portrait = page.locator('.dialogue-portrait')
    await expect(page.getByRole('textbox', { name: '訊息輸入' })).toBeEnabled()
    if (info.project.name !== 'desktop') {
      await expect(portrait).toBeHidden()
      expect(requests).toEqual([])
      return
    }
    const image = portrait.locator('img')
    await expect(image).toHaveAttribute('src', /^data:image\/png/, { timeout: 20000 })
    await expect(portrait.locator('canvas')).toHaveCount(0)
    const first = await image.getAttribute('src')
    const reads = requests.filter(path => path === '/api/outfits').length
    expect(reads).toBeGreaterThan(0)
    await page.setViewportSize({ width: 768, height: 1024 })
    await expect(portrait).toBeHidden()
    await page.setViewportSize({ width: 1440, height: 900 })
    await expect(image).toBeVisible()
    expect(requests.filter(path => path === '/api/outfits')).toHaveLength(reads)
    await page.evaluate(() => {
      sessionStorage.setItem('dialogue-end', 'ended')
      sessionStorage.setItem('socrates:e2e-outfits', JSON.stringify([1, 2, 3].map(number => ({
        number, active: number === 2, clothes: 'robe_classic', shoes: 'sandals', hat: 'straw_hat', accessory: null,
      }))))
    })
    await page.goto('/conversations/dialogue-end')
    await expect(image).toHaveAttribute('src', /^data:image\/png/, { timeout: 20000 })
    await expect(page.getByRole('textbox', { name: '訊息輸入' })).toHaveCount(0)
    expect(await image.getAttribute('src') === first).toBe(false)
    // The widest hat must not touch the edge of the picture.
    const touchesEdge = await image.evaluate(async (el) => {
      const img = el as HTMLImageElement
      await img.decode()
      const canvas = document.createElement('canvas')
      canvas.width = img.naturalWidth
      canvas.height = img.naturalHeight
      const context = canvas.getContext('2d')!
      context.drawImage(img, 0, 0)
      const { width, height } = canvas
      return [[0, 0, 1, height], [width - 1, 0, 1, height], [0, 0, width, 1]]
        .some(([x, y, w, h]) => context.getImageData(x!, y!, w!, h!).data.some((value, index) => index % 4 === 3 && value > 0))
    })
    expect(touchesEdge).toBe(false)
    await expectNoA11yViolations(page)
  })

  test('uses the default portrait without WebGL 2', async ({ page }, info) => {
    test.skip(info.project.name !== 'desktop', 'desktop layout only')
    await page.addInitScript(() => {
      const original = HTMLCanvasElement.prototype.getContext
      Object.defineProperty(HTMLCanvasElement.prototype, 'getContext', {
        value(this: HTMLCanvasElement, type: string, ...args: unknown[]) {
          return type === 'webgl2' ? null : Reflect.apply(original, this, [type, ...args])
        },
      })
    })
    await page.goto('/conversations/dialogue-normal')
    await expect(page.locator('.dialogue-portrait img')).toHaveAttribute('src', /companion-default-dialogue/, { timeout: 20000 })
    await expect(page.getByRole('textbox', { name: '訊息輸入' })).toBeEnabled()
  })
})
