import assert from 'node:assert/strict'
import { chromium } from 'playwright'
import { readFile } from 'node:fs/promises'

const url = 'http://127.0.0.1:4739/'
const browser = await chromium.launch({ args: ['--enable-unsafe-swiftshader'] })
const errors = []
try {
  const page = await browser.newPage({ viewport: { width: 1440, height: 900 } })
  page.on('console', (msg) => {
    if (msg.type() === 'error') errors.push(msg.text())
  })
  page.on('pageerror', (err) => errors.push(err.message))
  await page.goto(url)
  await page.locator('canvas[data-ready]').waitFor({ timeout: 10000 })
  const canvas = page.locator('canvas')
  const angle = () => page.locator('#degrees').textContent()
  await canvas.press('ArrowRight')
  assert.equal(await angle(), '15°')
  const box = await canvas.boundingBox()
  await page.mouse.move(box.x + box.width / 2, box.y + box.height / 2)
  await page.mouse.down()
  await page.mouse.move(box.x + box.width / 4, box.y + box.height / 2)
  await page.mouse.up()
  assert.equal(await angle(), '105°')
  await page.locator('select').selectOption('blueprint')
  assert.equal(await page.locator('.stage').getAttribute('data-style'), 'blueprint')
  const select = async (name) => page.getByRole('radio', { name, exact: true }).check()
  for (const name of ['休閒西裝', '運動鞋', '經典墨鏡', '圓圈耳環', '金邊禮袍']) await select(name)
  assert.equal(await page.locator('input[name="accessory"]:checked').inputValue(), 'hoop')
  assert.equal(await page.locator('input[name="shoes"]:checked').inputValue(), 'sneakers')
  await page.getByRole('button', { name: '側面', exact: true }).click()
  assert.equal(await angle(), '90°')
  // The finish must change the exported model itself, independent of the backdrop.
  async function exportImage() {
    const download = page.waitForEvent('download')
    await page.locator('#export').click()
    return readFile(await (await download).path())
  }
  const original = await exportImage()
  const print = page.getByRole('button', { name: '銅版淡彩' })
  assert.equal(await print.count(), 1)
  await print.click()
  assert.equal(await angle(), '90°')
  assert.equal(await page.locator('input[name="accessory"]:checked').inputValue(), 'hoop')
  const engraved = await exportImage()
  assert.notDeepEqual(engraved, original)
  await page.getByRole('button', { name: '原作' }).click()
  assert.deepEqual(await exportImage(), original)
  await print.click()
  await select('古典長袍')
  const download = page.waitForEvent('download')
  await page.getByRole('button', { name: /匯出縮圖/ }).click()
  const file = await download
  assert.match(file.suggestedFilename(), /\.webp$/)
  const bytes = await readFile(await file.path())
  assert.equal(bytes.toString('ascii', 8, 12), 'WEBP')
  const stats = await page.evaluate(
    async (src) => {
      const img = new Image()
      img.src = src
      await img.decode()
      const ctx = new OffscreenCanvas(512, 512).getContext('2d')
      ctx.drawImage(img, 0, 0)
      const data = ctx.getImageData(0, 0, 512, 512).data
      let count = 0,
        min = 512,
        max = 0
      for (let i = 3; i < data.length; i += 4) {
        if (!data[i]) continue
        count++
        const y = Math.floor(i / (512 * 4))
        min = Math.min(y, min)
        max = Math.max(y, max)
      }
      return { size: [img.width, img.height], count, min, max }
    },
    'data:image/webp;base64,' + bytes.toString('base64'),
  )
  assert.deepEqual(stats.size, [512, 512])
  assert.ok(stats.count > 30000 && stats.count < 110000 && stats.min > 0 && stats.max < 495)
  await page.getByRole('button', { name: '恢復預設' }).click()
  assert.equal(await page.locator('input[name="clothes"]:checked').inputValue(), 'robe_classic')
  assert.equal(await angle(), '0°')
  for (const name of ['素色底衣（暫代）', '赤腳（暫代）', '復古圓框', '不配戴']) {
    await page.locator('fieldset:enabled').getByRole('radio', { name, exact: true }).check()
  }
  assert.equal(await page.locator('input[name="accessory"]:checked').inputValue(), '')
  for (const width of [375, 768, 1440]) {
    await page.setViewportSize({ width, height: 850 })
    assert.ok(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth))
  }
  await page.addInitScript(() => {
    const original = HTMLCanvasElement.prototype.getContext
    HTMLCanvasElement.prototype.getContext = function (type, ...args) {
      return type === 'webgl2' ? null : original.call(this, type, ...args)
    }
  })
  await page.reload()
  assert.ok(page.url().includes('finish=vedute'))
  await page.locator('#fallback').waitFor()
  assert.ok(await page.locator('#export').isDisabled())
  await page.locator('#fallback img').evaluate((img) => img.decode())
  assert.ok(await page.locator('#fallback img').evaluate((img) => img.naturalWidth === 512))
  assert.match(await page.locator('#fallback img').getAttribute('src'), /vedute.webp$/)
  assert.deepEqual(errors, [])
  console.log('Browser checks passed', stats)
} finally {
  await browser.close()
}
