import { readFileSync } from 'node:fs'
import Ajv from 'ajv'

const ajv = new Ajv({ strict: true })
const schema = (name) =>
  ajv.compile(
    JSON.parse(readFileSync(new URL('../spec/' + name + '.v1.schema.json', import.meta.url), 'utf8')),
  )
export const capabilities = schema('engine')
export const snapshot = schema('metrics')
