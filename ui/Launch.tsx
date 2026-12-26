import { useEffect, useRef, useState } from 'react'
import { Check, Copy, Cpu, LoaderCircle, Play, RotateCw, Save, Trash2 } from 'lucide-react'
import {
  call,
  pollVisible,
  type LaunchOptions,
  type LaunchPreset,
  type LocalModel,
  type PlanChoice,
  type LaunchPreview,
  type LaunchPlan,
} from './api'
import './launch.css'
import { benchOptions, planChanges, shareCode, type SharedLaunch } from './share'

const profiles = { auto: '自动', chat: '对话', agent: 'Agent', api: 'API 吞吐', long: '长上下文' } as const
const names: Record<string, string> = {
  auto: '自动',
  on: '开启',
  off: '关闭',
  deny: '仅 GPU 专家',
  allow: '允许混推',
  strict: '严格模式',
  pooled: '内存池',
  mmap: '文件映射',
  native: '原生',
  single: '单卡',
  dflash2: 'DFlash2',
  dspark: 'DSpark',
  dfly: 'DFly2.1',
}
const label = (v: string) => names[v] ?? v.toUpperCase()
const gib = (n: number) => (n / 1024).toFixed(1) + ' GiB'
const tokens = (n: number) => (n % 1024 === 0 ? n / 1024 + 'K' : n.toLocaleString())
const parts = [
  ['fixed', '固定权重', '#066b5c'],
  ['expert_cache', '专家', '#36ab8a'],
  ['kv', 'KV 缓存', '#6087c3'],
  ['workspace', '工作区', '#e8ab52'],
  ['graphs', '计算图', '#9287ba'],
  ['draft', '草稿', '#ce735e'],
] as const
type Preset = Omit<LaunchPreset, 'id'>
function loadPresets(key: string): Preset[] {
  try {
    const items = JSON.parse(localStorage.getItem(key) ?? '[]')
    if (Array.isArray(items))
      return items.filter((p) => typeof p?.name === 'string' && p.options && typeof p.options === 'object')
  } catch {
    /* Storage may be disabled. */
  }
  return []
}
function Estimate({ plan: p, budget }: { plan: LaunchPlan; budget: number }) {
  const e = p.estimate_mib
  return (
    <div className="lp-estimate">
      <div className="fh-row">
        <strong>每卡预计峰值</strong>
        <b>
          {gib(e.peak)} <small>/ {gib(budget)}</small>
        </b>
      </div>
      <div className="lp-meter">
        {parts.map(([key, name, color]) => (
          <i
            key={key}
            title={name + ' · ' + e[key] + ' MiB'}
            style={{ background: color, width: (e[key] * 100) / budget + '%' }}
          />
        ))}
        <i className="lp-extra" style={{ width: ((e.peak - e.steady) * 100) / budget + '%' }} />
      </div>
      <div className="lp-legend">
        {parts.map(([key, name, color]) => (
          <div key={key} title={e[key] + ' MiB'}>
            <i style={{ background: color }} />
            {name}
            <strong>{e[key] < 1024 ? e[key] + ' MiB' : gib(e[key])}</strong>
          </div>
        ))}
      </div>
      <div className="fh-row">
        <small>
          稳态 {gib(e.steady)} · 主存 {gib(e.host)}
        </small>
        <small>斜纹为启动余量</small>
      </div>
    </div>
  )
}
export function LaunchPanel({
  model,
  shared,
  initial,
  active,
  disabled,
  onStart,
}: {
  model: LocalModel
  shared?: SharedLaunch
  initial?: LaunchOptions
  active?: LocalModel
  disabled: boolean
  onStart: (choice?: PlanChoice) => void
}) {
  const storage = 'fastllm-hub.launch.v1.' + model.id
  const [legacy] = useState(() => loadPresets(storage))
  const [saved, setSaved] = useState<Preset[]>([])
  const [pending, setPending] = useState(false)
  const [reload, setReload] = useState(0)
  const revision = useRef(0)
  const [clipboard, setClipboard] = useState<{ command: string; ok: boolean }>()
  const [name, setName] = useState('')
  const [storageError, warn] = useState('')
  const [options, set] = useState<LaunchOptions>(initial ?? {})
  const [attempt, refresh] = useState(0)
  const [last, show] = useState<LaunchPreview>()
  const [error, fail] = useState('')
  const [waiting, wait] = useState(true)
  const [index, select] = useState(0)
  const [advanced, expand] = useState(false)
  const preview = waiting || error ? undefined : last
  const plan = preview?.plans[index]
  const changes = shared && preview && plan && planChanges(shared, plan, preview.devices.length, options)
  const command = preview?.commands?.[index]
  const code =
    plan &&
    shareCode(model, {
      plan,
      options: benchOptions({ draft_tokens: 0, ...options }),
      context: plan.context,
      concurrency: plan.concurrency,
      prefix_cache: plan.prefix_cache,
    })
  const desc = last?.description
  const limits = desc?.limits
  const single = desc?.parallel.length === 0
  const hybrid = model.engine === 'fasthy4flash' || limits?.experts !== false
  const vision = options.vision === 'on'
  const draftMissing =
    desc?.speculative.length === 1 &&
    ['dflash2', 'dfly'].includes(desc.speculative[0]) &&
    last?.draft_limit === 0
  function edit(next: LaunchOptions) {
    wait(true)
    fail('')
    select(0)
    set(next)
  }
  function patch(key: keyof LaunchOptions, value: string | number | number[]) {
    const next = { ...options, [key]: value }
    if (next.vision === 'on') {
      next.concurrency = 1
      next.prefix_cache = 'off'
      next.speculative = 'off'
    }
    if (next.speculative === 'off') {
      delete next.threshold
      delete next.draft_tokens
    }
    edit(next)
  }
  useEffect(() => {
    const current = ++revision.current
    call('preset.list', { id: model.id })
      .then(({ presets }) => {
        if (current === revision.current) {
          setSaved(presets)
          warn('')
        }
      })
      .catch((e) => {
        if (current === revision.current) warn(String(e))
      })
    return () => {
      revision.current++
    }
  }, [model.id, reload])
  async function updatePreset(key: string, value?: LaunchOptions) {
    const current = ++revision.current
    setPending(true)
    try {
      const params = { id: model.id, name: key }
      const { presets } = value
        ? await call('preset.save', { ...params, options: value, replace: saved.some((s) => s.name === key) })
        : await call('preset.delete', params)
      if (current === revision.current) {
        setSaved(presets)
        warn('')
        if (!value && key === name) setName('')
      }
    } catch (e) {
      warn(String(e))
    } finally {
      setPending(false)
    }
  }
  async function copyCommand(line: string) {
    try {
      await navigator.clipboard.writeText(line)
      setClipboard({ command: line, ok: true })
      setTimeout(
        () => setClipboard((value) => (value?.command === line && value.ok ? undefined : value)),
        2000,
      )
    } catch {
      setClipboard({ command: line, ok: false })
    }
  }
  useEffect(() => {
    let live = true
    let stop: (() => void) | undefined
    const failure = (e: unknown) => {
      if (live) {
        fail(String(e).replace(/^Error: /, ''))
        wait(false)
      }
      return false as const
    }
    let timer = setTimeout(async () => {
      try {
        const { plan_id } = await call('engine.plan', { id: model.id, options })
        if (!live) return
        stop = pollVisible(
          (signal) => call('engine.plan.read', { id: plan_id }, signal),
          (result) => {
            if (result.status !== 'ready') return 180
            fail('')
            show(result)
            wait(false)
            timer = setTimeout(() => fail('预览已过期，请刷新资源。'), 280000)
          },
          failure,
        )
      } catch (e) {
        failure(e)
      }
    }, 260)
    return () => {
      live = false
      stop?.()
      clearTimeout(timer)
    }
  }, [model.id, options, attempt])
  const field = (key: keyof LaunchOptions, title: string, values: string[] = []) => (
    <label>
      {title}
      <select
        disabled={vision && (key === 'prefix_cache' || key === 'speculative')}
        value={String(options[key] ?? 'auto')}
        onChange={(e) => patch(key, e.target.value)}
      >
        {Array.from(new Set(['auto', ...values, String(options[key] ?? 'auto')])).map((v) => (
          <option key={v} value={v}>
            {label(v)}
          </option>
        ))}
      </select>
    </label>
  )
  const number = (key: keyof LaunchOptions, title: string, hint = '自动', max = 1048576) => (
    <label>
      {title}
      <input
        type="number"
        disabled={vision && key === 'concurrency'}
        min="0"
        max={max}
        step={1}
        placeholder={hint}
        value={String(options[key] || '')}
        onChange={(e) => patch(key, Number(e.target.value))}
      />
    </label>
  )
  const devices = options.devices ?? []
  const status = active?.id === model.id ? '重启模型' : active ? '切换并启动' : '启动模型'
  const mismatch = preview && !preview.plans.length
  const warnShort = (what: string, n: number) => (n > 0 ? what + '还需 ' + n.toLocaleString() + ' MiB。' : '')
  return (
    <div className="fh-launch">
      <div className="lp-heading">
        <Cpu size={17} />
        <strong>{model.name}</strong>
        <small>{model.engine}</small>
        <button
          className="fh-text"
          onClick={() => {
            setName('')
            edit({})
          }}
        >
          恢复自动
        </button>
      </div>
      <div className="lp-grid">
        <section className="lp-config">
          <div className="lp-tabs">
            {Object.entries(profiles).map(([key, value]) => (
              <button
                key={key}
                aria-pressed={(options.profile ?? 'auto') === key}
                onClick={() => patch('profile', key)}
              >
                {value}
              </button>
            ))}
          </div>
          <details open={!!initial || !!shared}>
            <summary>调整上下文、并发和显卡</summary>
            <div className="lp-fields">
              {number(
                'context',
                '上下文 · tokens',
                last ? '自动 · 上限 ' + tokens(last.max_context) : '自动',
                last?.max_context,
              )}
              {number('concurrency', '最大并发', '自动', limits?.concurrency ?? 128)}
              {((limits?.vision && model.quant !== 'GGUF') || vision) &&
                field('vision', '图片理解', ['on', 'off'])}
              {field('prefix_cache', '前缀缓存', ['on', 'off'])}
              {field('speculative', '推测解码', ['off', ...(draftMissing ? [] : (desc?.speculative ?? []))])}
              {number('gpu_mib', '每卡预算 · MiB')}
              {hybrid
                ? field('offload', '专家放置', ['allow', 'deny'])
                : number('host_mib', '主存预算 · MiB', '自动', 16777216)}
            </div>
            <div className="lp-devices">
              <span>GPU</span>
              <button aria-pressed={!devices.length} onClick={() => patch('devices', [])}>
                自动
              </button>
              {Array.from(new Set([...(last?.hardware.map((g) => g.id) ?? []), ...devices])).map((id) => {
                const gpu = last?.hardware.find((g) => g.id === id)
                const on = devices.includes(id)
                return (
                  <button
                    key={id}
                    title={
                      gpu
                        ? gpu.name +
                          ' · SM ' +
                          gpu.sm +
                          ' · 空闲 ' +
                          gib(gpu.free) +
                          ' · 可回收 ' +
                          gib(gpu.reclaim)
                        : '不可用'
                    }
                    disabled={
                      !on &&
                      ((!single && devices.length >= 2) ||
                        !!(desc?.sm && gpu?.sm !== desc.sm && !desc.supported_sms?.includes(gpu?.sm ?? -1)))
                    }
                    aria-pressed={on}
                    onClick={() =>
                      patch(
                        'devices',
                        on ? devices.filter((i) => i !== id) : single ? [id] : [...devices, id],
                      )
                    }
                  >
                    {id}
                  </button>
                )
              })}
            </div>
          </details>
          {vision ? (
            <small>图片模式使用单槽，关闭前缀缓存和推测解码。</small>
          ) : draftMissing ? (
            <small>当前没有可用的 {label(desc.speculative[0])} 草稿，自动模式使用普通解码。</small>
          ) : (
            model.engine === 'fasthy4flash' && (
              <small>DFly2.1 仅用于单槽贪心解码，支持单卡或双卡 TP，最多 7 个候选。</small>
            )
          )}
          <details open={advanced} onToggle={(e) => expand(e.currentTarget.open)}>
            <summary>引擎高级参数</summary>
            <div className="lp-fields">
              {field('engine', '引擎', [model.engine])}
              {field('memory', '内存管理', desc?.memory)}
              {(!!desc?.kv.length || options.kv) && field('kv', 'KV 格式', desc?.kv)}
              {(!!desc?.precision.length || options.precision) &&
                field('precision', '计算精度', desc?.precision)}
              {options.speculative !== 'off' && (!draftMissing || !!options.draft_tokens) && (
                <>
                  {number('draft_tokens', '草稿长度', '自动', limits?.draft_tokens ?? 8)}
                  {(limits?.threshold !== false || (options.threshold && options.threshold !== 'auto')) &&
                    field('threshold', '草稿阈值', ['0', '0.1', '0.2', '0.3', '0.5'])}
                </>
              )}
              {(!single || (options.parallel && options.parallel !== 'auto')) &&
                field('parallel', '双卡并行', desc?.parallel)}
              {(limits?.resident !== false || !!options.resident) &&
                number('resident', 'GPU 常驻 KV · tokens')}
              {number('chunk', '预填充分块', '自动', limits?.chunk ?? 131072)}
              {number(
                'threads',
                ['fastnano', 'fastmuse'].includes(model.engine) ? '加载线程' : 'CPU 线程',
                '自动',
                limits?.threads ?? 256,
              )}
              {hybrid && number('host_mib', '主存预算 · MiB', '自动', 16777216)}
              {(desc?.engram || options.engram) && field('engram', 'Engram', desc?.engram)}
            </div>
          </details>
          <details>
            <summary>节点预设 {saved.length ? ' · ' + saved.length : ''}</summary>
            <div className="fh-row">
              <small>与此节点的命令行和其他客户端共享</small>
              <button
                className="fh-text"
                aria-label="刷新预设"
                disabled={pending}
                onClick={() => setReload((n) => n + 1)}
              >
                <RotateCw />
                刷新
              </button>
            </div>
            <div className="lp-presets">
              {saved.map((s) => (
                <div key={s.name}>
                  <button
                    onClick={() => {
                      edit({ ...s.options })
                      setName(s.name)
                    }}
                  >
                    {s.name}
                  </button>
                  <button
                    aria-label={'删除 ' + s.name}
                    disabled={pending}
                    onClick={() => updatePreset(s.name)}
                  >
                    <Trash2 size={14} />
                  </button>
                </div>
              ))}
            </div>
            <div className="lp-save">
              <input
                placeholder="保存当前参数，不保存显存探测结果"
                maxLength={64}
                value={name}
                onChange={(e) => setName(e.target.value)}
              />
              <button
                className="fh-btn"
                disabled={pending || !name.trim()}
                onClick={() => updatePreset(name.trim(), options)}
              >
                <Save />
                {saved.some((s) => s.name === name.trim()) ? '更新' : '保存'}
              </button>
            </div>
            {storageError && <small role="alert">{storageError}</small>}
            {legacy.length > 0 && (
              <>
                <small>旧版本机预设 · 选中后点击保存即可同步到节点</small>
                <div className="lp-presets">
                  {legacy.map((s) => (
                    <div key={s.name}>
                      <button
                        onClick={() => {
                          edit({ ...s.options })
                          setName(s.name)
                        }}
                      >
                        {s.name}
                      </button>
                    </div>
                  ))}
                </div>
              </>
            )}
          </details>
        </section>
        <section className="lp-preview" aria-live="polite">
          <div className="fh-row">
            <strong>启动预览</strong>
            <button
              className="fh-text"
              disabled={waiting}
              onClick={() => {
                wait(true)
                fail('')
                select(0)
                refresh((a) => a + 1)
              }}
            >
              <RotateCw />
              刷新资源
            </button>
          </div>
          {waiting ? (
            <div className="lp-message">
              <LoaderCircle className="fh-spin" />
              正在读取权重信息与可用资源…
            </div>
          ) : error ? (
            <div className="lp-message" role="alert">
              {error}
            </div>
          ) : mismatch ? (
            <div className="lp-message" role="alert">
              当前设置无法启动。{warnShort('每卡', preview.gpu_short_mib)}
              {warnShort('主存', preview.host_short_mib)}模型上下文上限为 {tokens(preview.max_context)}
              。请调整预算或解除部分固定参数。
            </div>
          ) : (
            preview &&
            plan && (
              <>
                {changes && (
                  <small role="status">
                    {changes.length
                      ? '与分享配置不同 · ' + changes.join('、')
                      : '本机规划通过 · 与分享的启动参数一致'}
                  </small>
                )}
                <small>
                  {preview.hardware.find((g) => g.id === preview.devices[0])?.name} · GPU{' '}
                  {preview.devices.join(' + ')} · {label(plan.parallel)}
                </small>
                <div className="lp-choices">
                  {preview.plans.map((p, i) => (
                    <button key={i} aria-pressed={i === index} onClick={() => select(i)}>
                      <b>{i ? '备选 ' + i : '推荐'}</b>
                      <span>
                        {tokens(p.context)} · {p.concurrency} 并发 ·{' '}
                        {p.draft_tokens ? label(p.speculative) + ' × ' + p.draft_tokens : '无推测'}
                      </span>
                      <span>{p.mode === 'hybrid' ? '混推' : 'GPU'}</span>
                    </button>
                  ))}
                </div>
                <Estimate plan={plan} budget={preview.gpu_mib} />
                <div className="lp-resolved">
                  <span>
                    前缀缓存 <b>{plan.prefix_cache ? '开启' : '关闭'}</b>
                  </span>
                  <span>
                    KV <b>{label(plan.kv)}</b>
                  </span>
                  <span>
                    分块 <b>{plan.chunk}</b>
                  </span>
                  <span>{label(plan.memory)}</span>
                  {plan.draft_tokens > 0 && limits?.threshold !== false && (
                    <span>
                      阈值 <b>{label(plan.threshold)}</b>
                    </span>
                  )}
                  {plan.resident > 0 && (
                    <span>
                      常驻 KV <b>{tokens(plan.resident)}</b>
                    </span>
                  )}
                  {plan.precision !== 'auto' && <span>{label(plan.precision)}</span>}
                </div>
                <small>
                  {plan.context <
                  (options.context ||
                    { agent: 65536, long: 262144, api: 16384, chat: 32768, auto: 32768 }[
                      options.profile ?? 'auto'
                    ])
                    ? plan.context === preview.max_context
                      ? '已达到模型上下文上限。'
                      : '已按预算缩短自动上下文。'
                    : ''}
                  {plan.concurrency < (options.concurrency || (options.profile === 'api' ? 4 : 1))
                    ? '已降低自动并发。'
                    : ''}
                  {plan.mode === 'hybrid' ? '部分专家由主存承载，速度取决于 CPU 和内存带宽。' : ''}
                  预算是规划估算，实际占用随驱动、工作区与缓存变化。
                </small>
              </>
            )
          )}
        </section>
      </div>
      <div className="lp-foot">
        <small>
          {active
            ? '将停止 ' + active.name + '，保留聊天记录。'
            : '留空的参数由引擎规划，已指定的值保持固定。'}
        </small>
        {[code, command].map(
          (line) =>
            line && (
              <button key={line} className="fh-btn" title={line} onClick={() => copyCommand(line)}>
                {clipboard?.command === line && clipboard.ok ? (
                  <>
                    <Check />
                    已复制
                  </>
                ) : (
                  <>
                    <Copy />
                    {line === code ? '复制配置码' : '复制命令'}
                  </>
                )}
              </button>
            ),
        )}
        {clipboard && !clipboard.ok && [code, command].includes(clipboard.command) && (
          <textarea
            className="lp-command"
            aria-label="已选中，请手动复制"
            readOnly
            value={clipboard.command}
            autoFocus
            onFocus={(e) => e.target.select()}
            onClick={(e) => e.currentTarget.select()}
          />
        )}
        {error.includes('兼容启动') ? (
          <button className="fh-btn" disabled={disabled} onClick={() => onStart()}>
            兼容启动 · 16K
          </button>
        ) : (
          <button
            className="fh-btn primary"
            disabled={disabled || !plan}
            onClick={() => preview && onStart({ plan_id: preview.plan_id, candidate: index })}
          >
            <Play />
            {status}
          </button>
        )}
      </div>
    </div>
  )
}
