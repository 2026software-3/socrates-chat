// Renders the page-header plates from the entry's 3D agora into src/assets/plates/. Needs ffmpeg with libsvtav1 for the AVIF files.
// Usage: npm run plates:images [-- <building> ...], e.g. `south`. Without names it renders all seven.
import { execFileSync } from 'node:child_process'
import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import path from 'node:path'
import { chromium } from '@playwright/test'
import { createServer } from 'vite'

const assets = path.resolve(import.meta.dirname, '../src/assets/plates')
const drafts = mkdtempSync(path.join(tmpdir(), 'plates-'))
const server = await createServer({ server: { port: 5181 }, logLevel: 'error' })
await server.listen()
const browser = await chromium.launch({ args: ['--enable-unsafe-swiftshader'] })
try {
  const page = await browser.newPage()
  await page.goto(`${server.resolvedUrls!.local[0]}__design/companion`)
  const images = await page.evaluate(async (only) => {
    const file = '/src/design/header-plates.ts'
    const { engrave } = await import(file)
    return engrave(only) as Record<string, string>
  }, process.argv.slice(2))
  if (!Object.keys(images).length) throw new Error('No building matches; see src/components/vedute/entry/plan.ts')
  mkdirSync(assets, { recursive: true })
  for (const [name, url] of Object.entries(images)) {
    const bytes = Buffer.from(url.split(',')[1]!, 'base64')
    if (name.endsWith('.webp')) {
      writeFileSync(path.join(assets, name), bytes)
      continue
    }
    const draft = path.join(drafts, name)
    writeFileSync(draft, bytes)
    execFileSync('ffmpeg', [
      '-loglevel', 'error', '-y', '-i', draft, '-frames:v', '1', '-c:v', 'libsvtav1', '-preset', '3', '-crf', '46',
      '-pix_fmt', 'yuv420p', path.join(assets, name.replace('.png', '.avif')),
    ], { env: { ...process.env, SVT_LOG: '1' } })
  }
  console.log(`${Object.keys(images).length} files in ${path.relative(process.cwd(), assets)}`)
} finally {
  await browser.close()
  await server.close()
  rmSync(drafts, { recursive: true })
}
