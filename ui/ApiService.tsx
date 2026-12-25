import { useState, useEffect } from 'react'
import { Check, Copy, KeyRound, Terminal, Activity, Server, RefreshCw, ArrowUpRight } from 'lucide-react'
import { call, pollVisible, type StudioState, type ServiceState, type Sample } from './api'
import './service.css'

function CopyButton({ value, label = '复制' }: { value: () => Promise<string> | string; label?: string }) {
  const [result, set] = useState('')
  async function copy() {
    try {
      await navigator.clipboard.writeText(await value())
      set('已复制')
    } catch {
      set('复制失败')
    }
    setTimeout(() => set(''), 1900)
  }
  return (
    <button className="svc-copy" onClick={copy}>
      {result === '已复制' ? <Check /> : <Copy />}
      {result || label}
    </button>
  )
}
const names: Record<string, string> = {
  'chat/completions': 'Chat Completions',
  'images/generations': '图像生成',
  responses: 'Responses',
  messages: 'Messages',
  completions: 'Completions',
}
export function ApiService({ info, go }: { info: StudioState; go: (p: 'runtime' | 'dashboard') => void }) {
  const [state, update] = useState<ServiceState>()
  const [logs, recent] = useState<Sample[]>([])
  const [endpoint, choose] = useState('chat/completions')
  const [error, fail] = useState('')
  const [warn, confirm] = useState(false)
  const [pending, saving] = useState(false)
  const [shell, setShell] = useState(navigator.userAgent.includes('Windows') ? 'PowerShell' : 'Bash')
  useEffect(() => {
    return pollVisible(
      (signal) => Promise.all([call('api.state', null, signal), call('metrics.recent', null, signal)]),
      ([s, m]) => {
        update(s)
        choose((current) =>
          s.endpoints.includes(current) ? current : (s.endpoints[0] ?? 'chat/completions'),
        )
        recent(
          m.samples
            .filter((r) => r.source === 'api')
            .reverse()
            .slice(0, 6),
        )
        fail('')
        return 3000
      },
      (e) => fail(String(e)),
    )
  }, [])
  async function change(rotate = false) {
    try {
      saving(true)
      update(
        rotate ? await call('api.rotate', null) : await call('api.configure', { enabled: !state?.enabled }),
      )
      fail('')
      confirm(false)
    } catch (e) {
      fail(String(e))
    } finally {
      saving(false)
    }
  }
  const base =
    location.protocol === 'http:' && location.hostname !== 'tauri.localhost'
      ? location.origin
      : state?.port
        ? 'http://127.0.0.1:' + state.port
        : ''
  const ready = info.engine.status === 'ready'
  const model = ready ? info.engine.id : '<model-id>'
  const input = 'Write one sentence about CUDA.'
  const body = JSON.stringify(
    endpoint === 'images/generations'
      ? { model, prompt: 'A sunrise over West Lake', n: 1 }
      : {
          model,
          ...(endpoint === 'responses'
            ? { input, max_output_tokens: 128 }
            : endpoint === 'completions'
              ? { prompt: input, max_tokens: 128 }
              : { messages: [{ role: 'user', content: input }], max_tokens: 128 }),
          stream: true,
        },
  )
  const url = base + '/v1/' + endpoint
  const sample =
    shell === 'Bash'
      ? [
          'curl -N ' + url,
          '  -H "Authorization: Bearer $FASTLLM_HUB_API_KEY"',
          '  -H "Content-Type: application/json"',
          "  -d '" + body.replaceAll("'", "'\\''") + "'",
        ].join(' \\\n')
      : `$headers = @{ Authorization = "Bearer $env:FASTLLM_HUB_API_KEY" }
$body = '${body.replaceAll("'", "''")}'
Invoke-RestMethod -Method Post -Uri '${url}' -Headers $headers -ContentType 'application/json' -Body $body`
  return (
    <section className="svc">
      <div className="svc-head">
        <div>
          <h1>API 服务</h1>
          <p>将当前模型接入本机应用和开发工具</p>
        </div>
        <button
          className={'fh-btn ' + (state?.enabled ? '' : 'primary')}
          disabled={!state?.port || pending}
          onClick={() => change()}
        >
          <Server />
          {state?.enabled ? '关闭服务' : '开启服务'}
        </button>
      </div>
      {error && <div className="fh-error">{error}</div>}
      {state && !state.port && (
        <div className="fh-error">
          请使用 fastllm-hub serve 17862 启动节点，再以 --connect 17862 打开桌面端。
        </div>
      )}
      <div className="svc-panel">
        <div className="svc-title">
          <h2>
            <KeyRound />
            连接信息
          </h2>
          <span className={state?.enabled ? 'online' : ''}>
            {!state
              ? '连接中'
              : !state.enabled
                ? '已关闭'
                : !ready
                  ? '等待模型'
                  : state.busy
                    ? '正在生成'
                    : '服务就绪'}
          </span>
        </div>
        <div className="svc-line">
          <label>Base URL</label>
          <code>{base ? base + '/v1' : '—'}</code>
          {base && <CopyButton value={() => base + '/v1'} />}
        </div>
        <div className="svc-line">
          <label>模型 ID</label>
          <code>{ready ? model : '尚未启动'}</code>
          {ready ? (
            <CopyButton value={() => model!} />
          ) : (
            <button className="svc-copy" onClick={() => go('runtime')}>
              启动模型
              <ArrowUpRight />
            </button>
          )}
        </div>
        <div className="svc-line">
          <label>API Key</label>
          <code>{state?.hint ? 'fh-••••••••••••' + state.hint : '开启后生成'}</code>
          {state?.enabled && (
            <div className="svc-cluster">
              <CopyButton label="复制密钥" value={async () => (await call('api.key', null)).key} />
              <button className="svc-copy" onClick={() => confirm(!warn)}>
                <RefreshCw />
                重置
              </button>
            </div>
          )}
        </div>
        {warn && state?.enabled && (
          <div className="svc-title">
            <p>重置后现有客户端需要更换密钥。</p>
            <button className="fh-btn" disabled={pending} onClick={() => change(true)}>
              确认重置
            </button>
          </div>
        )}
        <p>仅监听本机回环地址。关闭服务或重启节点会使密钥失效。端口由 fastllm-hub serve 指定。</p>
      </div>
      <div className="svc-panel">
        <div className="svc-title">
          <h2>
            <Terminal />
            调用示例
          </h2>
          <select aria-label="选择终端" value={shell} onChange={(e) => setShell(e.target.value)}>
            <option>PowerShell</option>
            <option>Bash</option>
          </select>
        </div>
        <div className="svc-tabs">
          {(state?.endpoints ?? []).map((k) => (
            <button key={k} aria-pressed={k === endpoint} onClick={() => choose(k)}>
              {names[k]}
            </button>
          ))}
        </div>
        <div className="svc-code">
          <div>
            <span>
              POST　/v1/{endpoint}
              {ready &&
                info.engine.native_protocols &&
                (info.engine.native_protocols.includes(endpoint) ? ' · 引擎原生' : ' · Hub 转换')}
            </span>
            <CopyButton label="复制命令" value={() => sample} />
          </div>
          <pre>{sample}</pre>
        </div>
        <p>
          先将密钥保存到当前终端的 FASTLLM_HUB_API_KEY。
          {endpoint === 'messages'
            ? 'Messages 也支持 x-api-key。'
            : endpoint === 'responses'
              ? 'Responses 仅支持无状态请求。'
              : ''}{' '}
          通过 GET /v1/models 查询模型，/v1/capabilities 查询协议能力，/v1/metrics 读取节点指标。
        </p>
      </div>
      <div className="svc-panel">
        <div className="svc-title">
          <h2>
            <Activity />
            最近调用
          </h2>
          <button className="svc-copy" onClick={() => go('dashboard')}>
            查看仪表盘
            <ArrowUpRight />
          </button>
        </div>
        <p>
          当前使用 {state?.active ?? 0} / {state?.capacity ?? 0} 个请求槽位。并发已满时返回
          429，本次启动已拒绝 {state?.rejected ?? 0} 次。
        </p>
        {logs.map((r, i) => (
          <div className="svc-log" key={i}>
            <time>{new Date(r.at).toLocaleTimeString()}</time>
            <code>/{r.protocol}</code>
            <span>
              {r.prompt} → {r.tokens} tokens
            </span>
            <span>{r.elapsed_ms} ms</span>
            <b className={r.status >= 400 ? 'bad' : ''}>{r.status}</b>
          </div>
        ))}
        {!logs.length && <p>通过 API 完成调用后，这里会显示耗时和用量。</p>}
      </div>
    </section>
  )
}
