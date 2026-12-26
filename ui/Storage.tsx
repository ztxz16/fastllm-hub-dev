import { useEffect, useState } from 'react'
import { invoke } from '@tauri-apps/api/core'
import { HardDrive, Plus, ScanSearch, Check, Unlink, FolderOpen } from 'lucide-react'
import { call, pollVisible, type StudioState, type ScanItem } from './api'
import { fmt } from './Downloads'

type Operation = 'storage.default' | 'storage.import' | 'storage.remove' | 'storage.detach'

export default function Storage({
  info,
  refresh,
  importing,
  openInstalled,
}: {
  info: StudioState
  refresh: (s: StudioState) => void
  importing: boolean
  openInstalled: () => void
}) {
  const [path, setPath] = useState('')
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState('')
  const [scanning, scan] = useState('')
  const [results, show] = useState<ScanItem[]>()
  const [notice, notify] = useState('')
  const [selected, select] = useState('')
  const [confirm, ask] = useState<{ op: Operation; id: string; name: string }>()
  const locked = busy || !!scanning
  const items = [...info.models, ...(info.drafts ?? [])]
  const imports = items.filter((m) => m.imported)
  async function run(op: Operation | 'scan' | 'add' | 'choose', id: string) {
    setBusy(true)
    setError('')
    notify('')
    ask(undefined)
    try {
      if (op === 'add' || op === 'choose') {
        const folder = op === 'choose' ? await invoke<string | null>('choose_folder') : path.trim()
        if (!folder) return
        const existing = info.locations?.find((l) => l.path === folder)
        id = existing?.id ?? (await invoke<string>('add_storage', { path: folder }))
        refresh(await call('studio.state', null))
        setPath('')
        if (!importing) {
          notify(existing ? '此位置已登记。' : '位置已添加，可以扫描已有模型。')
          return
        }
        op = 'scan'
      }
      if (op === 'scan') {
        show(undefined)
        await call('storage.scan', { id })
        select(id)
        scan(id)
      } else {
        const state = await call(op, { id })
        refresh(state)
        if (op === 'storage.import') {
          const found = results?.find((r) => r.key === id)
          show(results?.filter((r) => r.id !== found?.id))
          notify('已只读导入，可在「已安装」中使用。')
        } else {
          if (op !== 'storage.default') show(undefined)
          notify(
            op === 'storage.default'
              ? '新下载将优先使用该目录。'
              : op === 'storage.detach'
                ? '已取消关联，原文件保留。'
                : '位置已移除，磁盘文件保留。',
          )
        }
      }
    } catch (e) {
      setError(String(e).replace(/^Error: /, ''))
    } finally {
      setBusy(false)
    }
  }
  useEffect(() => {
    if (!scanning) return
    return pollVisible(
      (signal) => call('storage.results', { id: scanning }, signal),
      (result) => {
        if (result.scanning) return 350
        scan('')
        show(result.items)
        if (!result.items.length) notify('没有找到新的完整模型。请检查模型配置、分片及分词器。')
      },
      (e) => {
        scan('')
        setError(String(e))
        return false
      },
    )
  }, [scanning])
  return (
    <div className="dl-locations">
      <small>
        {importing
          ? '在推理节点选择模型目录或上级目录。扫描后可只读关联，不复制或移动原文件。'
          : '下载到推理节点。切换默认位置只影响新任务，已安装和未完成的文件留在原目录。'}
      </small>
      {info.local_storage && (
        <button className="fh-btn primary" disabled={locked} onClick={() => void run('choose', '')}>
          <FolderOpen />
          {importing ? '选择目录并扫描' : '选择目录'}
        </button>
      )}
      {importing && !!imports.length && (
        <button className="fh-text" onClick={openInstalled}>
          查看已安装模型 →
        </button>
      )}
      {info.locations?.map((loc) => (
        <section key={loc.id}>
          <div className="dl-line">
            <HardDrive size={17} />
            <strong>{loc.path}</strong>
            {loc.default && <span className="dl-status done">默认</span>}
          </div>
          <small>
            {loc.online ? (
              <>
                受管文件 {fmt(loc.used)} · 同盘预留 {fmt(loc.reserved)}
                {loc.free_bytes != null && ' · 可用 ' + fmt(loc.free_bytes)}
              </>
            ) : (
              '目录离线，请检查挂载'
            )}
          </small>
          <div className="fh-controls">
            {!importing && !loc.default && loc.id !== 'default' && (
              <button
                className="fh-text"
                disabled={locked}
                onClick={() => ask({ id: loc.id, op: 'storage.remove', name: loc.path })}
              >
                移除位置
              </button>
            )}
            {!importing && !loc.default && (
              <button
                className="fh-btn"
                disabled={!loc.online || locked}
                onClick={() => run('storage.default', loc.id)}
              >
                设为默认
              </button>
            )}
            <button className="fh-btn" disabled={!loc.online || locked} onClick={() => run('scan', loc.id)}>
              <ScanSearch />
              {scanning === loc.id ? '正在扫描…' : '扫描模型'}
            </button>
          </div>
        </section>
      ))}
      {info.local_storage ? (
        <form
          onSubmit={(e) => {
            e.preventDefault()
            void run('add', '')
          }}
        >
          <input
            aria-label="模型目录"
            placeholder="节点上已有目录的绝对路径"
            value={path}
            onChange={(e) => setPath(e.target.value)}
          />
          <button className="fh-btn" disabled={locked || !path.trim()}>
            <Plus />
            {importing ? '添加并扫描' : '添加位置'}
          </button>
        </form>
      ) : (
        <small>
          浏览器和远程客户端只能扫描已授权目录。添加位置请在推理节点执行{' '}
          <code>fastllm-hub storage add "目录绝对路径"</code>，本页会自动刷新。
        </small>
      )}
      {error && (
        <div className="fh-error" role="alert">
          {error}
        </div>
      )}
      {notice && (
        <div className="dl-feedback" role="status">
          <Check size={16} />
          {notice}
        </div>
      )}
      {confirm && (
        <section>
          <strong>
            {confirm.op === 'storage.remove' ? '移除存储位置' : '取消只读关联'} · {confirm.name}
          </strong>
          <small>此操作不会删除磁盘上的文件。</small>
          <div className="fh-controls">
            <button className="fh-btn" onClick={() => ask(undefined)}>
              取消
            </button>
            <button className="fh-btn primary" disabled={locked} onClick={() => run(confirm.op, confirm.id)}>
              确认
            </button>
          </div>
        </section>
      )}
      {!!results?.length && (
        <>
          <h3>扫描结果 · {results.length}</h3>
          <small>检查目录及下两级子目录。按配置和文件索引识别，导入不复制或校验整套权重。</small>
          {results.map((r) => (
            <section key={r.key}>
              <div className="dl-line">
                <FolderOpen size={16} />
                <strong>{r.name}</strong>
              </div>
              <small>{r.path}</small>
              <div className="dl-line">
                <small>
                  {r.engine} · {r.quant} · {fmt(r.size)}
                </small>
                <button
                  className="fh-btn primary"
                  disabled={
                    locked || r.conflict || !info.locations?.some((l) => l.id === selected && l.online)
                  }
                  onClick={() => run('storage.import', r.key)}
                >
                  {r.conflict ? '已有同款模型或任务' : '只读导入'}
                </button>
              </div>
            </section>
          ))}
        </>
      )}
      {!importing && !!imports.length && (
        <>
          <h3>只读关联 · {imports.length}</h3>
          {imports.map((m) => (
            <section key={m.id}>
              <div className="dl-line">
                <strong>{m.name}</strong>
                <button
                  className="fh-text"
                  disabled={locked || m.in_use}
                  onClick={() => ask({ op: 'storage.detach', id: m.id, name: m.name })}
                >
                  <Unlink size={13} /> 取消关联
                </button>
              </div>
              <small>{m.file}</small>
            </section>
          ))}
        </>
      )}
    </div>
  )
}
