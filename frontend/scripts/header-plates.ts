// Renders the page-header plates of the Athenian agora from the entry's 3D model.
import { mkdirSync, writeFileSync } from 'node:fs'
import path from 'node:path'
import { chromium } from '@playwright/test'
import { createServer } from 'vite'

const out = path.resolve(process.env.OUT ?? path.resolve(import.meta.dirname, '../src/assets/plates'))
const server = await createServer({ server: { port: 5196 }, logLevel: 'error' })
await server.listen()
const browser = await chromium.launch({ args: ['--enable-unsafe-swiftshader'] })
try {
  const page = await browser.newPage()
  page.on('console', (m) => m.type() === 'error' && console.error(m.text()))
  await page.goto(`${server.resolvedUrls!.local[0]}__design/companion`)
  const images = await page.evaluate(async (only) => {
    const file = '/src/design/header-plates.ts'
    const { engrave } = await import(file)
    return engrave(only) as Record<string, string>
  }, process.argv.slice(2))
  mkdirSync(out, { recursive: true })
  for (const [name, url] of Object.entries(images)) writeFileSync(path.join(out, `${name}.png`), Buffer.from(url.split(',')[1]!, 'base64'))
  console.log(Object.keys(images).join(' '))
} finally {
  await browser.close()
  await server.close()
}
