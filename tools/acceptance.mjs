// Optional bridge for maintainers. Building and running Hub never loads this module.
import { existsSync } from 'node:fs'
import { fileURLToPath } from 'node:url'

const entry = new URL('../../fastllm-acceptance/hub/run.mjs', import.meta.url)
if (!existsSync(entry)) {
  console.error('Hub integration tests require the private fastllm-acceptance checkout next to Hub.')
  console.error('For standalone checks, run npm run check and cargo test --locked.')
  process.exitCode = 2
} else {
  process.env.FASTLLM_HUB_DIR = fileURLToPath(new URL('../', import.meta.url))
  await import(entry)
}
