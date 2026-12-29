// Renders the still figure, the 512×512 part thumbnails and the 256×256 avatar layers from the 3D models into src/assets/.
// Usage: npm run companion:images [-- <id> ...]. Use `default` or `dialogue` for the two still figures, and `avatar` for the head and the plain shirt of the avatar. Without ids it renders everything.
import { mkdirSync, writeFileSync } from 'node:fs'
import path from 'node:path'
import { chromium } from '@playwright/test'
import { createServer } from 'vite'

const assets = path.resolve(import.meta.dirname, '../src/assets')
const server = await createServer({ server: { port: 5180 }, logLevel: 'error' })
await server.listen()
const browser = await chromium.launch({ args: ['--enable-unsafe-swiftshader'] })
try {
  const page = await browser.newPage()
  await page.goto(`${server.resolvedUrls!.local[0]}__design/companion`)
  const images = await page.evaluate(async (only) => {
    const file = '/src/design/companion-photos.ts'
    const { photograph } = await import(file)
    return photograph(only) as Record<string, string>
  }, process.argv.slice(2))
  if (!Object.keys(images).length) throw new Error('No part matches; see src/components/vedute/companion/parts-index.ts')
  for (const [name, url] of Object.entries(images)) {
    const file = path.join(assets, name)
    mkdirSync(path.dirname(file), { recursive: true })
    const bytes = Buffer.from(url.split(',')[1]!, 'base64')
    writeFileSync(file, bytes)
    console.log(`${path.relative(process.cwd(), file)}  ${Math.round(bytes.length / 1024)} KB`)
  }
} finally {
  await browser.close()
  await server.close()
}
