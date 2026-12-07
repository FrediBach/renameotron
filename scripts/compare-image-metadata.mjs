// Compares image metadata from the web build (exifr) with the desktop build (Rust).
// Usage: node scripts/compare-image-metadata.mjs <image>...
// Keep the exifr options and field mapping in sync with src/lib/platform/browser.ts.
import { execFileSync } from 'node:child_process'
import { readFile } from 'node:fs/promises'
import exifr from 'exifr'

const paths = process.argv.slice(2)
if (!paths.length) { console.error('Usage: node scripts/compare-image-metadata.mjs <image>...'); process.exit(2) }

async function web(path) {
  if (!/\.(jpe?g|tiff?|heic|heif|avif|png)$/i.test(path)) return {}
  try {
    const tags = await exifr.parse(await readFile(path), {
      tiff: { pick: ['DateTimeOriginal', 'Model', 'ExifImageWidth', 'ExifImageHeight', 'ImageWidth', 'ImageHeight'] },
      gps: false,
      ihdr: true,
    })
    if (!tags) return {}
    const metadata = {}
    if (tags.DateTimeOriginal instanceof Date && Number.isFinite(tags.DateTimeOriginal.getTime())) metadata.taken = tags.DateTimeOriginal.getTime()
    if (typeof tags.Model === 'string' && tags.Model.trim()) metadata.camera = tags.Model.trim()
    const width = tags.ExifImageWidth ?? tags.ImageWidth ?? tags.width
    const height = tags.ExifImageHeight ?? tags.ImageHeight ?? tags.height
    if (typeof width === 'number' && width > 0) metadata.width = width
    if (typeof height === 'number' && height > 0) metadata.height = height
    return metadata
  } catch { return {} }
}

const output = execFileSync('cargo', ['run', '--quiet', '--example', 'probe_metadata', '--', ...paths], { cwd: new URL('../src-tauri', import.meta.url), encoding: 'utf8' })
const desktop = new Map(output.trim().split('\n').map(line => JSON.parse(line)).map(row => [row.path, row.metadata]))
let mismatches = 0
for (const path of paths) {
  const sorted = value => JSON.stringify(Object.fromEntries(Object.entries(value ?? {}).sort(([a], [b]) => a.localeCompare(b))))
  const a = sorted(await web(path)), b = sorted(desktop.get(path))
  const same = a === b
  if (!same) mismatches++
  console.log(`${same ? 'same' : 'DIFF'}  ${path}\n      web     ${a}\n      desktop ${b}`)
}
console.log(`\n${paths.length - mismatches}/${paths.length} files match.`)
process.exit(mismatches ? 1 : 0)
