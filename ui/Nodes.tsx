import { useState } from 'react'
import { invoke, isTauri } from '@tauri-apps/api/core'
import { Check, ExternalLink, Plus, Trash2 } from 'lucide-react'
import { call, type Advice, type Gpu, type StudioState } from './api'
import { fmt } from './Downloads'
import { gib } from './ModelFit'

type NodeEntry = { name: string; port: number }
type Snapshot = { os: string; version: string; gpus?: Gpu[]; free_bytes?: number | null }
const key = 'fastllm-hub.nodes.v1'
const valid = (port: number) => Number.isInteger(port) && port > 0 && port <= 65535
function saved(): NodeEntry[] {
  try {
    const items = JSON.parse(localStorage.getItem(key) ?? '[]')
    return items.filter((v: NodeEntry) => valid(v?.port) && typeof v.name === 'string').slice(0, 32)
  } catch {
    return []
  }
}
export default function Nodes({ info, advice }: { info?: StudioState; advice?: Advice }) {
  const desktop = isTauri()
  const [list, set] = useState(saved)
  const [name, rename] = useState('')
  const [port, change] = useState('17861')
  const [notice, say] = useState('')
  const [error, fail] = useState('')
  const [busy, wait] = useState(false)
  const [ssh, host] = useState('')
  const current = desktop ? info?.node_port : Number(location.port)
  const url = (port: number) => 'http://127.0.0.1:' + port + '/'
  const entry = { name: name.trim() || '节点 ' + port, port: Number(port) }
  const command =
    'ssh -N -o ExitOnForwardFailure=yes -L 127.0.0.1:' +
    (valid(entry.port) ? entry.port : 17861) +
    ':127.0.0.1:' +
    (valid(entry.port) ? entry.port : 17861) +
    ' ' +
    (/^[a-zA-Z0-9_][\w.-]*@[a-zA-Z0-9][\w.-]*$/.test(ssh) ? ssh : 'user@server')
  function persist(next: NodeEntry[]) {
    fail('')
    try {
      if (next.length > 32) throw Error('最多保存 32 个节点')
      localStorage.setItem(key, JSON.stringify(next))
      set(next)
      say('节点列表已保存到此客户端。')
    } catch (e) {
      fail(String(e))
    }
  }
  async function test(n: NodeEntry, open = false) {
    if (!valid(n.port) || busy) return
    wait(true)
    say('')
    fail('')
    try {
      let state: Snapshot
      if (desktop) state = await invoke<Snapshot>('connect_node', { port: n.port, open })
      else {
        const info = await call('studio.state', null, AbortSignal.timeout(6000))
        const metrics = await call('metrics.recent', null, AbortSignal.timeout(6000))
        state = { ...info, gpus: metrics.hardware?.gpus }
      }
      say(
        [
          open ? '已打开独立窗口' : '连接成功',
          n.name,
          state.os,
          'v' + state.version,
          ...(state.gpus ?? []).map((g) => g.name + (g.total ? ' ' + gib(g.total) : '')),
          state.free_bytes != null ? '磁盘可用 ' + fmt(state.free_bytes) : '',
        ]
          .filter(Boolean)
          .join(' · '),
      )
    } catch (e) {
      fail(String(e))
    } finally {
      wait(false)
    }
  }
  function actions(n: NodeEntry) {
    return (
      <div className="fh-controls">
        {(desktop || current === n.port) && (
          <button className="fh-text" disabled={busy || !valid(n.port)} onClick={() => void test(n)}>
            测试连接
          </button>
        )}
        {desktop ? (
          <button
            className="fh-btn primary"
            disabled={busy || !valid(n.port) || current === n.port}
            onClick={() => void test(n, true)}
          >
            打开节点
            <ExternalLink />
          </button>
        ) : (
          valid(n.port) && (
            <a className="fh-btn" href={url(n.port)} target="_blank" rel="noopener noreferrer">
              在新标签页打开
              <ExternalLink />
            </a>
          )
        )}
      </div>
    )
  }
  return (
    <div className="node-list">
      <section>
        <strong>
          当前节点 · {current ? '127.0.0.1:' + current : '本机'} {info?.os}
        </strong>
        <small>
          {info
            ? [
                'v' + info.version,
                ...(advice?.gpus ?? []).map((g) => g.name + ' · ' + gib(g.available)),
                info.free_bytes != null ? '磁盘可用 ' + fmt(info.free_bytes) : '',
              ]
                .filter(Boolean)
                .join(' · ')
            : '连接中断'}
        </small>
        {!desktop && (
          <button
            className="fh-text"
            disabled={busy}
            onClick={() => void test({ name: '当前节点', port: current || 80 })}
          >
            测试当前连接
          </button>
        )}
      </section>
      {list.map((n) => (
        <section key={n.port}>
          <div className="fh-row">
            <b>
              {n.name} · {n.port}
            </b>
            <button
              className="fh-icon"
              aria-label={'移除 ' + n.name}
              onClick={() => persist(list.filter((x) => x.port !== n.port))}
            >
              <Trash2 />
            </button>
          </div>
          {actions(n)}
        </section>
      ))}
      <h3>添加推理节点</h3>
      <small>
        连接本机服务或已建立的 SSH 隧道。节点之间请使用不同的本地端口。
        {desktop
          ? '在新窗口中打开，不中断当前任务。'
          : '浏览器仅能测试当前连接，其他端口请在新标签页中检查。'}
      </small>
      <div className="node-fields">
        <label>
          名称
          <input
            maxLength={36}
            placeholder="例如推理服务器"
            value={name}
            onChange={(e) => rename(e.target.value)}
          />
        </label>
        <label>
          本地端口
          <input type="number" min="1" max="65535" value={port} onChange={(e) => change(e.target.value)} />
        </label>
      </div>
      <div className="fh-row">
        <button
          className="fh-btn"
          disabled={!valid(entry.port)}
          onClick={() => persist([...list.filter((n) => n.port !== entry.port), entry])}
        >
          <Plus />
          {list.some((n) => n.port === entry.port) ? '更新' : '保存'}
        </button>
        {actions(entry)}
      </div>
      {busy && <small>正在连接…</small>}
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
      <details>
        <summary>如何连接远程服务器？</summary>
        <p>在服务器上启动 Hub，保持服务运行。</p>
        <code>fastllm-hub serve {valid(entry.port) ? entry.port : 17861}</code>
        <p>在本机终端运行以下命令并保持窗口打开。仅转发到本机，不要公开管理端口。</p>
        <input
          aria-label="SSH 目标"
          placeholder="user@server"
          value={ssh}
          maxLength={128}
          onChange={(e) => host(e.target.value.trim())}
        />
        <code>{command}</code>
        <button
          className="fh-text"
          onClick={async () => {
            try {
              await navigator.clipboard.writeText(command)
              say('已复制隧道命令。')
            } catch {
              fail('请手动复制命令。')
            }
          }}
        >
          复制命令
        </button>
      </details>
    </div>
  )
}
