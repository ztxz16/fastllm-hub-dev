// Executed as the Agent uid inside the same filesystem as Harness.
const fs = require('node:fs')
const path = require('node:path')
function check(ok, error) {
  if (!ok) throw new Error(error)
}
function run({ tool, args }) {
  const root = process.cwd()
  const file = path.resolve(root, args.path)
  check(
    !path.isAbsolute(args.path) && (file === root || file.startsWith(root + '/')),
    'Use a relative project path',
  )
  let cursor = root
  for (const segment of path.relative(root, file).split('/')) {
    cursor = path.join(cursor, segment)
    const stat = fs.lstatSync(cursor, { throwIfNoEntry: false })
    check(!stat?.isSymbolicLink(), 'Symbolic links are unavailable')
    if (cursor !== file) {
      if (!stat && tool === 'write_file') fs.mkdirSync(cursor)
      else check(stat?.isDirectory(), 'Missing parent directory')
    }
  }
  if (tool === 'list_files')
    return (
      fs
        .readdirSync(file, { withFileTypes: true })
        .slice(0, 250)
        .map((e) => e.name + (e.isDirectory() ? '/' : ''))
        .join('\n') || '(empty)'
    )
  const stat = fs.lstatSync(file, { throwIfNoEntry: false })
  check(
    !stat || (stat.isFile() && stat.nlink === 1 && stat.size <= 262144),
    'Expected a regular file up to 256 KiB',
  )
  let contents = args.content
  if (tool === 'read_file' || tool === 'edit_file') {
    const original = new TextDecoder('utf-8', { fatal: true }).decode(fs.readFileSync(file))
    if (tool === 'read_file')
      return original.length > 12000 ? original.slice(0, 12000) + '\n[truncated]' : original
    check(
      args.old_text && typeof args.new_text === 'string' && original.split(args.old_text).length === 2,
      'Expected one exact match',
    )
    contents = original.replace(args.old_text, () => args.new_text)
  } else check(tool === 'write_file', 'Unknown tool')
  check(typeof contents === 'string' && Buffer.byteLength(contents) <= 262144, 'Expected text up to 256 KiB')
  const temp = path.join(path.dirname(file), '.edit-' + crypto.randomUUID())
  fs.writeFileSync(temp, contents, { flag: 'wx', mode: stat?.mode ?? 0o600 })
  try {
    fs.renameSync(temp, file)
  } finally {
    fs.rmSync(temp, { force: true })
  }
  return 'Saved ' + args.path
}
try {
  process.stdout.write(run(JSON.parse(fs.readFileSync(0, 'utf8'))))
} catch (error) {
  process.stdout.write(String(error.message).slice(0, 512))
  process.exitCode = 1
}
