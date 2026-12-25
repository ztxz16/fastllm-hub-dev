// Build one offline HTML file with Vite's bundled transform pipeline.
import { build } from 'vite'
import { readFileSync, writeFileSync, mkdirSync } from 'node:fs'
import { dirname, resolve } from 'node:path'
const out = resolve(process.argv[2] || '.local/site/index.html')
const data = Object.fromEntries(
  ['README.md', 'peak.mjs', 'peak.check.mjs'].map((f) => [f, readFileSync('examples/gpu-shift/' + f, 'utf8')]),
)
const { output } = await build({
  configFile: false,
  logLevel: 'error',
  define: { CHALLENGE: JSON.stringify(data) },
  build: {
    write: false,
    target: 'es2022',
    rollupOptions: { input: 'site/app.mjs', output: { format: 'iife' } },
  },
})
if (output.length !== 1) throw Error('Expected a standalone script')
const html = readFileSync('site/index.html', 'utf8').replace('/* APP */', () =>
  output[0].code.replace(/<\/script/gi, '<\\/script'),
)
mkdirSync(dirname(out), { recursive: true })
writeFileSync(out, html)
console.log(out)
