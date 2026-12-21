import { readFile } from 'node:fs/promises'
import { gzipSync } from 'node:zlib'
import { chromium } from 'playwright'

// Start a fresh browser for each sample. No cache warming or network throttling.
const times = []
const resources = new Set(['index.html'])
for (let i = 0; i < 5; i++) {
  const browser = await chromium.launch({ args: ['--enable-unsafe-swiftshader'] })
  try {
    const page = await browser.newPage({ viewport: { width: 1440, height: 900 } })
    const url = new URL('http://127.0.0.1:4739/')
    if (process.argv.includes('--vedute')) url.searchParams.set('finish', 'vedute')
    await page.goto(url.href)
    await page.waitForFunction(() => performance.getEntriesByName('companion-visible').length)
    times.push(await page.evaluate(() => performance.getEntriesByName('companion-visible')[0].startTime))
    for (const name of await page.evaluate(() =>
      performance.getEntriesByType('resource').map((entry) => entry.name),
    )) {
      const url = new URL(name)
      if (url.origin === 'http://127.0.0.1:4739') resources.add(url.pathname.slice(1))
    }
    if (i === 0) {
      console.log(
        browser.version(),
        await page.evaluate(() => {
          const gl = document.querySelector('canvas').getContext('webgl2')
          const ext = gl.getExtension('WEBGL_debug_renderer_info')
          return ext && gl.getParameter(ext.UNMASKED_RENDERER_WEBGL)
        }),
      )
    }
  } finally {
    await browser.close()
  }
}
console.log('First display (ms)', times, 'median', times.toSorted((a, b) => a - b)[2])
const summary = {}
for (const name of resources) {
  const data = await readFile(name)
  const family = name.startsWith('node_modules/')
    ? 'three'
    : name.startsWith('model/')
      ? 'model'
      : name.endsWith('.webp')
        ? 'webp'
        : 'viewer'
  const row = (summary[family] ??= { count: 0, bytes: 0, compressed: 0 })
  row.count++
  row.bytes += data.length
  row.compressed += family === 'webp' ? data.length : gzipSync(data, { level: 9 }).length
}
console.table(summary)
