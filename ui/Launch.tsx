import { useEffect, useRef, useState } from 'react'
import { Check, Copy, Cpu, LoaderCircle, Play, RefreshCw, Save } from 'lucide-react'
import {
  call,
  fixedLaunchOptions,
  pollVisible,
  type LaunchOptions,
  type LaunchPreset,
  type LocalModel,
  type PlanChoice,
  type LaunchPreview,
  type LaunchPlan,
} from './api'
import {
  draftMethods, draftName, draftSetting, isResourceError, resourceLimits, resourceSummary, withDraftSetting,
} from './launchResources'
import { useLaunchArgs } from './LaunchArgs'
import { optionsKey } from './Library'
import './launch.css'
import { benchOptions, planChanges, shareCode, type SharedLaunch } from './share'

const profiles = {
  auto: ['高速', '优先单路响应速度，目标上下文 128K。默认开启前缀缓存和动态推测解码。'],
  long: ['长上下文', '优先使用模型支持的最长上下文，资源不足时自动缩短。'],
  api: ['多并发', '优先满足并发需求，再争取 128K 上下文。默认关闭推测解码。'],
} as const
const names: Record<string, string> = {
  auto: '自动',
  on: '开启',
  off: '关闭',
  deny: '仅用显存',
  allow: '允许混推',
  cpu: '系统内存',
  tp: '张量并行 (TP)',
  pp: '流水线并行 (PP)',
  strict: '严格模式',
  pooled: '内存池',
  mmap: '文件映射',
  native: '原生',
  single: '单卡',
  ...draftMethods,
}
const label = (v: string) => names[v] ?? v.toUpperCase()
const gib = (n: number) => (n / 1024).toFixed(1) + ' GiB'
const mib = (n: number) => n < 1024 ? n + ' MiB' : +(n / 1024).toFixed(2) + ' GiB'
const tokens = (n: number) => (n === 1048576 ? '1M' : n % 1024 === 0 ? n / 1024 + 'K' : n.toLocaleString())
const tokenPresets = {
  context: [0, 65536, 131072, 262144, 1048576],
  resident: [0, 4096, 8192, 16384, 32768, 65536],
}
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
  editing,
  temporary,
  entryMode = false,
  suggestedTitle,
  online,
  openResources = false,
  onSaved,
  initial,
  active,
  disabled,
  onStart,
}: {
  model: LocalModel
  editing?: LaunchPreset
  temporary?: string
  entryMode?: boolean
  suggestedTitle?: string
  online: boolean
  openResources?: boolean
  onSaved: (preset: LaunchPreset, resourcesChanged: boolean) => void
  shared?: SharedLaunch
  initial?: LaunchOptions
  active?: LocalModel
  disabled: boolean
  onStart: (choice?: PlanChoice, preset?: string) => void
}) {
  const storage = 'fastllm-hub.launch.v1.' + model.id
  const [legacy] = useState(() => loadPresets(storage))
  const [pending, setPending] = useState(false)
  const [clipboard, setClipboard] = useState<{ command: string; ok: boolean }>()
  const suggestedName = editing?.name || suggestedTitle || model.name
  const [name, setName] = useState(suggestedName)
  const [storageError, warn] = useState('')
  const [saved, markSaved] = useState(false)
  const [savedLimits, markLimits] = useState(false)
  const [unit, setUnit] = useState<1024 | 1>(() =>
    [initial?.gpu_mib, initial?.host_mib].some((v) => v && v % 1024) ? 1 : 1024,
  )
  const [options, set] = useState<LaunchOptions>(() => fixedLaunchOptions(initial))
  const args = useLaunchArgs(model.id, options, (next) => {
    setUnit([next.gpu_mib, next.host_mib].some((v) => v && v % 1024) ? 1 : 1024)
    edit(next)
  }, openResources)
  const { resources } = args
  const beforeVision = useRef<LaunchOptions | undefined>(undefined)
  const [attempt, refresh] = useState(0)
  const [last, show] = useState<LaunchPreview>()
  const [error, fail] = useState('')
  const [waiting, wait] = useState(true)
  const [index, select] = useState(0)
  const preview = waiting || error ? undefined : last
  const plan = preview?.plans[index]
  const impact = preview?.kvmem?.[index]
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
  const profile = options.profile === 'long' || options.profile === 'api' ? options.profile : 'auto'
  const devices = options.devices ?? []
  const vision = options.vision === 'on'
  const qwen = model.engine === 'fastq4'
  const stacked = qwen && model.quant === 'BF16'
  const hy = model.engine === 'fasthy4flash'
  const nano = model.engine === 'fastnano'
  const hybrid = hy || (model.engine !== 'fastmuse' && limits?.experts !== false)
  const supported =
    last?.hardware.filter((g) => !desc?.sm || g.sm === desc.sm || desc.supported_sms?.includes(g.sm)) ?? []
  const parallel = desc?.parallel.filter((p) =>
    !stacked && (model.engine !== 'fastmuse' || model.quant === 'W8A8') && !(hy && model.quant.startsWith('GGUF') && p === 'pp'),
  ) ?? []
  const single =
    !!last &&
    (!parallel.length ||
      supported.length < 2 ||
      (qwen && (options.memory === 'strict' || !!options.resident || options.engram === 'cpu')))
  const dual = devices.length === 2 || (options.parallel && options.parallel !== 'auto')
  const museGguf = model.engine === 'fastmuse' && model.quant.startsWith('GGUF')
  const precisions = desc?.precision.filter((p) => {
    if (museGguf) return p === 'bf16' || p === 'a8'
    if (stacked || model.quant.startsWith('GGUF')) return false
    if (model.engine === 'fastmuse') return model.quant === 'FP8 Block' && p === 'fp8'
    return !qwen || (model.quant === 'FP8' ? p === 'fp8' : p !== 'fp8')
  })
  const methods =
    desc?.speculative.filter((m) => {
      if (m === 'dflash2') return !stacked && last?.dflash !== false && (qwen || last?.draft_limit !== 0)
      if (last?.draft_limit === 0) return false
      if (m === 'dfly') return options.parallel !== 'pp' && (options.concurrency || 1) === 1
      return !(nano && options.parallel === 'pp')
    }) ?? []
  const selectedDraft =
    options.speculative && !['auto', 'off'].includes(options.speculative) ? options.speculative : undefined
  const muse = model.engine === 'fastmuse'
  const canDraft = !vision && (selectedDraft ? methods.includes(selectedDraft) : methods.length > 0)
  const draftMode = draftSetting(options, muse)
  const flashOnly = qwen && last?.draft_limit === 0 && methods.includes('dflash2')
  const width = selectedDraft === 'dflash2' || flashOnly ? 7 : last?.draft_limit || limits?.draft_tokens || 8
  const showWidth = !!options.draft_tokens ||
    (canDraft && draftMode !== 'off' && draftMode !== 'auto' && (!muse || draftMode === 'fixed'))
  const maxChunk = limits?.chunk ?? (nano ? 4096 : model.engine === 'fastdsv41' ? 65536 : 131072)
  const limitsSummary = resourceSummary(options)
  const budget = resourceLimits(options)
  const changed = JSON.stringify(resourceLimits(initial)) !== JSON.stringify(budget)
  const fixed = Object.keys(options).filter((key) => key !== 'profile' && !Object.hasOwn(budget, key))
  const custom = fixed.length > 0
  const advanced = fixed.some((key) =>
    [
      'parallel',
      'offload',
      'speculative',
      'draft_tokens',
      'threshold',
      'memory',
      'kv',
      'precision',
      'resident',
      'chunk',
      'threads',
      'engram',
    ].includes(key),
  )
  const goal = preview?.target
  const canVision = limits?.vision && !model.quant.startsWith('GGUF') && last?.weights_mib?.vision !== 0
  const maxContext = last?.max_context || 1048576
  const maxResident = Math.min(options.context || maxContext, maxContext)
  const minResident = hy ? Math.max(256, options.chunk || 0) : 1
  const kvUnavailable = stacked || muse || limits?.resident === false
  const kvConflict = qwen && (dual || options.memory === 'strict')
  const maxBatch = stacked ? 1 : limits?.concurrency ?? 128
  const maxThreads = limits?.threads ?? 256
  function checkSettings() {
    if ([options.gpu_mib, options.host_mib].some((v) => v != null && !Number.isInteger(v)))
      return '预算需精确到整数 MiB，请调整数值或切换到 MiB。'
    if (Object.values(options).some((v) => typeof v === 'number' && (!Number.isInteger(v) || v < 0)))
      return '请填写正整数，留空或填 0 即可恢复自动。'
    if ((options.gpu_mib ?? 0) > 1048576 || (options.host_mib ?? 0) > 16777216)
      return '每卡显存最多可填 1024 GiB，系统内存最多可填 16384 GiB。'
    if (devices.length === 1 && options.parallel && options.parallel !== 'auto')
      return '当前只选择了一张显卡。请再选一张卡，或将双卡并行改为自动。'
    if (options.context && (options.context < 2048 || options.context > maxContext))
      return '上下文长度应在 2K 到 ' + tokens(maxContext) + ' 之间。可直接点选长度，或留空自动选择。'
    if (options.concurrency && options.concurrency > maxBatch)
      return '最大并发不能超过 ' + maxBatch + '，留空可由引擎自动选择。'
    if (options.chunk && (options.chunk < 64 || options.chunk > maxChunk || (nano && options.chunk % 64)))
      return '预填充分块需在 64 到 ' + maxChunk + ' 之间' + (nano ? '，且为 64 的倍数。' : '。')
    if (options.threads && options.threads > maxThreads) return '线程数不能超过 ' + maxThreads + '。'
    if (options.resident && kvUnavailable) return '当前模型不支持 KVMem，请将 GPU 常驻 KV 恢复自动。'
    if (options.resident && kvConflict) return 'Qwen4 的 KVMem 需要单卡内存池。请将内存管理调回自动并选择单卡。'
    if (options.resident && options.resident > maxResident)
      return '请将常驻 KV 调小到上下文长度以内。'
    if (hy && options.resident && options.resident < minResident)
      return '混元常驻 KV 至少为 256，并且不能小于预填充分块。'
    if (options.draft_tokens && options.draft_tokens > width)
      return '当前推测方式最多支持 ' + width + ' 个草稿，请调小草稿长度或留空。'
    const draft = selectedDraft || options.draft_tokens || (options.threshold && options.threshold !== 'auto')
    if (hy && draft && (options.parallel === 'pp' || (options.concurrency ?? 0) > 1))
      return 'DFly2.1 需要单并发，支持单卡或双卡 TP。请调整并发和并行方式，或关闭推测解码。'
    if (options.parallel === 'pp' && nano && draft)
      return '流水线并行不支持 MTP。请关闭推测解码，或将双卡并行调回自动。'
  }
  const issue = checkSettings()
  const unitLabel = unit === 1024 ? 'GiB' : 'MiB'
  const showReminder = changed || savedLimits
  const advice = isResourceError(error)
    ? '请先检查所选显卡和预算，再调整启动配置。'
    : devices.length === 1 && options.parallel && options.parallel !== 'auto'
      ? '建议在启动配置中将双卡并行改为自动。'
      : devices.length === 2 && qwen && (options.memory === 'strict' || options.resident)
        ? '双卡需要使用内存池，并将常驻 KV 恢复自动。'
        : '建议核对启动配置中的上下文、并发和推测解码。'
  function reset() {
    edit(budget)
  }
  function edit(next: LaunchOptions, replace = true) {
    if (replace) beforeVision.current = undefined
    markSaved(false)
    markLimits(false)
    warn('')
    wait(true)
    fail('')
    select(0)
    set(fixedLaunchOptions(next))
  }
  function patch(key: keyof LaunchOptions, value: string | number | number[]) {
    const next: LaunchOptions = { ...options, [key]: value }
    if (key === 'draft_tokens' && value && flashOnly) next.speculative = 'dflash2'
    if (key === 'vision' && vision !== (value === 'on')) {
      if (value === 'on') {
        const { concurrency, prefix_cache, speculative, draft_tokens, threshold } = options
        beforeVision.current = { concurrency, prefix_cache, speculative, draft_tokens, threshold }
        Object.assign(next, { concurrency: 1, prefix_cache: 'off', speculative: 'off' })
      } else {
        Object.assign(
          next,
          beforeVision.current ?? { concurrency: 0, prefix_cache: 'auto', speculative: 'auto' },
        )
        beforeVision.current = undefined
      }
    }
    if (next.speculative === 'off') {
      delete next.threshold
      delete next.draft_tokens
    }
    edit(next, false)
  }
  function changeDraft(mode: string) {
    // Concurrency defaults to no draft. A manual opt-in needs a concrete method.
    const pin = profile === 'api' || (flashOnly && mode !== 'dynamic')
    const method = selectedDraft ?? (pin ? (methods[0] as LaunchOptions['speculative']) : 'auto')
    edit(withDraftSetting(options, mode, muse, method, plan?.draft_tokens || width), false)
  }
  const updateBeforeStart = index === 0 && !!editing?.name &&
    (name.trim() !== editing.name || optionsKey(editing.options) !== optionsKey(options))
  async function saveConfig() {
    if (pending || args.blocked || issue || !online || !name.trim()) return
    setPending(true)
    warn('')
    try {
      const preset = { id: model.id, name: name.trim(), options }
      await call('preset.save', { ...preset, previous: editing?.name || undefined, instance: temporary })
      setName(preset.name)
      markSaved(true)
      markLimits(changed)
      onSaved(preset, changed)
      return preset
    } catch (e) {
      warn(String(e).replace(/^Error: /, ''))
    } finally {
      setPending(false)
    }
  }
  async function launch() {
    if (!preview || args.blocked || pending) return
    const choice = { plan_id: preview.plan_id, candidate: index }
    if (updateBeforeStart) {
      const updated = await saveConfig()
      if (updated) onStart(choice, updated.name)
    } else onStart(choice, index === 0 ? editing?.name || undefined : undefined)
  }
  const nameField = (
    <label className="lp-config-name">
      启动项名称
      <input
        aria-label="启动项名称"
        placeholder={suggestedName}
        value={name}
        maxLength={64}
        onChange={(e) => {
          markSaved(false)
          setName(e.target.value)
          warn('')
        }}
      />
    </label>
  )
  const saveButton = (
    <button
      className={entryMode ? 'fh-btn primary' : 'fh-btn'}
      disabled={pending || args.blocked || !online || !!issue || index !== 0 || !name.trim()}
      onClick={() => void saveConfig()}
    >
      {pending ? <LoaderCircle className="fh-spin" /> : <Save />}
      {editing?.name ? '保存修改' : '保存启动项'}
    </button>
  )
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
    if (!model.supported || !online) {
      failure(issue || (!model.supported ? '安装匹配的引擎后即可预览和启动。' : '正在等待连接。'))
      return
    }
    const request = new AbortController()
    let timer = setTimeout(async () => {
      if (issue) return failure(issue)
      try {
        const { plan_id } = await call('engine.plan', { id: model.id, options }, request.signal)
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
      request.abort()
      stop?.()
      clearTimeout(timer)
    }
  }, [model.id, model.supported, online, options, attempt, issue])
  const field = (key: keyof LaunchOptions, title: string, values: string[] = []) => (
    <label>
      {title}
      <select
        aria-label={title}
        disabled={vision && (key === 'prefix_cache' || key === 'speculative')}
        value={String(options[key] ?? 'auto')}
        onChange={(e) => patch(key, e.target.value)}
      >
        {Array.from(new Set(['auto', ...values, String(options[key] ?? 'auto')])).map((v) => (
          <option key={v} value={v}>
            {key === 'engram' && qwen && v === 'mmap' ? '磁盘按需读取' : label(v)}
            {v !== 'auto' && !values.includes(v) ? '（不可用）' : ''}
          </option>
        ))}
      </select>
    </label>
  )
  const quickLengths = (key: keyof typeof tokenPresets) => (
    <div className="lp-quick" role="group" aria-label={key === 'context' ? '常用上下文长度' : 'KVMem 常驻长度'}>
      {tokenPresets[key].map((n) => {
        const reason = n > maxContext ? '超过模型上限 ' + tokens(maxContext)
          : key === 'resident' && n > maxResident ? '超过当前上下文长度'
          : key === 'resident' && n > 0 && n < minResident ? '常驻 KV 需覆盖预填充分块'
          : key === 'context' && n > 0 && n < (options.resident || 0) ? '请先调小 GPU 常驻 KV'
          : undefined
        return (
          <button
            key={n}
            aria-pressed={(options[key] ?? 0) === n}
            disabled={!!reason}
            title={reason}
            onClick={() => patch(key, n)}
          >
            {n ? tokens(n) : '自动'}
          </button>
        )
      })}
    </div>
  )
  const number = (key: keyof LaunchOptions, title: string, hint = '自动', max = 1048576) => {
    const locked = vision && key === 'concurrency'
    const scale = key === 'gpu_mib' || key === 'host_mib' ? unit : 1
    const id = 'lp-dialog-' + key
    return (
      <div className="lp-number">
        <div>
          <label htmlFor={id}>{title}</label>
          {!locked && !!options[key] && (
            <button className="fh-text" aria-label={title + '恢复自动'} onClick={() => patch(key, 0)}>
              恢复自动
            </button>
          )}
        </div>
        <input
          id={id}
          type="number"
          disabled={locked}
          min="0"
          max={max / scale}
          step={scale === 1 ? 1 : 0.5}
          placeholder={hint}
          value={options[key] ? Number(options[key]) / scale : ''}
          onChange={(e) => patch(key, Number(e.target.value) * scale)}
        />
      </div>
    )
  }
  const status = active?.id === model.id
    ? updateBeforeStart ? '保存并重启' : '重启模型'
    : active ? '切换并启动' : '启动模型'
  const mismatch = preview && !preview.plans.length
  const recovery = (
    <>
      {custom && !isResourceError(error) && !error.includes('兼容启动') && (
        <button className="fh-btn" onClick={() => edit({ ...budget, profile: options.profile })}>
          保留场景和资源限制，自动调参
        </button>
      )}
      {!resources && limitsSummary && (
        <button className="fh-text" onClick={() => args.select('resources')}>
          调整资源限制
        </button>
      )}
    </>
  )
  const warnShort = (what: string, n: number) => (n > 0 ? what + '还需 ' + n.toLocaleString() + ' MiB。' : '')
  return (
    <div className="fh-launch">
      <div className="lp-heading">
        <Cpu size={17} />
        <strong>{model.name}</strong>
      </div>
      <div className="lp-grid">
        <section className="lp-config">
          {nameField}
          {args.picker}
          {showReminder && (
            <div className="lp-reminder" role="status">
              <span>资源限制已更改。{advice}</span>
              {resources && (
                <button className="fh-text" onClick={() => args.select('form')}>
                  调整启动配置
                </button>
              )}
            </div>
          )}
          {args.editor || (resources ? (
            <div className="lp-resources">
              <div className="lp-section">
                <strong>可用显卡</strong>
                <button
                  className="fh-text"
                  disabled={!limitsSummary}
                  onClick={() => edit({ ...options, ...resourceLimits() }, false)}
                >
                  清除资源限制
                </button>
              </div>
              <div className="lp-devices" role="group" aria-label="选择显卡">
                <button aria-pressed={!devices.length} onClick={() => patch('devices', [])}>
                  自动选卡
                </button>
                {Array.from(new Set([...(last?.hardware.map((g) => g.id) ?? []), ...devices]))
                  .sort((a, b) => a - b)
                  .map((id) => {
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
                          !on && ((!single && devices.length >= 2) || !supported.some((g) => g.id === id))
                        }
                        aria-pressed={on}
                        onClick={() =>
                          patch(
                            'devices',
                            on ? devices.filter((i) => i !== id) : single ? [id] : [...devices, id],
                          )
                        }
                      >
                        GPU {id}
                      </button>
                    )
                  })}
              </div>

              <small>{single ? '当前配置支持单卡。' : '可指定一张或两张显卡，按选择顺序使用。'}</small>
              <div className="lp-section lp-budget-heading">
                <strong>内存预算</strong>
                <div className="lp-units" role="group" aria-label="预算单位">
                  <button onClick={() => setUnit(1024)} aria-pressed={unit === 1024}>
                    GiB
                  </button>
                  <button onClick={() => setUnit(1)} aria-pressed={unit === 1}>
                    MiB
                  </button>
                </div>
              </div>
              <div className="lp-fields">
                {number('gpu_mib', '每卡显存 · ' + unitLabel)}
                {number('host_mib', '系统内存 · ' + unitLabel, '自动', 16777216)}
              </div>
              <small>留空由 Hub 自动规划。预算用于筛选启动方案，实际占用可能有偏差。</small>
            </div>
          ) : (
            <>
              {limitsSummary && (
                <button className="lp-limit-summary" onClick={() => args.select('resources')}>
                  {limitsSummary}
                </button>
              )}
              <div className="lp-section">
                <strong>自动方案</strong>
                <button className="fh-text" onClick={reset} disabled={!custom && profile === 'auto'}>
                  {limitsSummary ? '参数恢复自动' : '全部恢复自动'}
                </button>
              </div>
              <div className="lp-tabs" role="group" aria-label="自动方案">
                {Object.entries(profiles).map(([key, [title]]) => (
                  <button key={key} disabled={stacked && key === 'api'} aria-pressed={profile === key} onClick={() => patch('profile', key)}>
                    {title}
                  </button>
                ))}
              </div>
              <p className="lp-guide">
                {vision
                  ? '图片模式使用单并发，暂时关闭前缀缓存和推测解码。'
                  : profile === 'long' && options.context
                    ? '已固定上下文长度。恢复自动后，Hub 会尽量使用模型支持的最长上下文。'
                    : profiles[profile][1]}
              </p>
              <div className="lp-section">
                <strong>模型参数</strong>
                <small>
                  {profile === 'long' && last?.max_context
                    ? '模型上限 ' + tokens(maxContext)
                    : '留空自动规划，只固定你填写的值'}
                </small>
              </div>
              <div className="lp-fields lp-main">
                {number(
                  'context',
                  '上下文长度 · tokens',
                  plan ? '自动 · ' + tokens(plan.context) : '自动',
                  maxContext,
                )}
                {number('concurrency', '最大并发', plan ? '自动 · ' + plan.concurrency : '自动', maxBatch)}
              </div>
              {quickLengths('context')}
              <div className="lp-fields lp-common">
                {field('prefix_cache', '前缀缓存', ['on', 'off'])}
                <label>
                  推测解码
                  <select aria-label="推测解码" value={draftMode} disabled={vision}
                    onChange={(e) => changeDraft(e.target.value)}>
                    {profile === 'api' && <option value="auto">自动（关闭）</option>}
                    <option value="dynamic" disabled={!canDraft}>动态推测解码</option>
                    <option value="fixed" disabled={!canDraft}>固定草稿长度</option>
                    {(!muse || draftMode === 'threshold') && (
                      <option value="threshold" disabled={!canDraft || limits?.threshold === false}>固定置信阈值</option>
                    )}
                    <option value="off">关闭</option>
                  </select>
                </label>
                {museGguf && (!!precisions?.length || options.precision) &&
                  field('precision', '激活精度', precisions)}
                {(canVision || vision || options.vision === 'off') &&
                  field('vision', '图片理解', ['on', 'off'])}
              </div>
              <details>
                <summary>高级参数 {advanced && <small>已调整</small>}</summary>
                <div className="lp-fields">
                  {((!single && devices.length !== 1 && parallel.length > 0) ||
                    (options.parallel && options.parallel !== 'auto')) &&
                    field('parallel', '双卡并行', single ? [] : parallel)}
                  {hybrid && field('offload', '专家放置', ['allow', 'deny'])}
                  {draftMode !== 'off' && (methods.length > 1 || selectedDraft) &&
                    field('speculative', '推测方式', methods)}
                  {showWidth &&
                    number('draft_tokens', draftMode === 'fixed' ? '草稿长度' : '草稿长度上限', '自动', width)}
                  {draftMode === 'threshold' && field('threshold', '置信阈值', ['0.1', '0.2', '0.3', '0.5'])}
                  {((desc && desc.memory.length > 1 && !stacked && !(qwen && dual)) ||
                    (options.memory && options.memory !== 'auto')) &&
                    field(
                      'memory',
                      '内存管理',
                      stacked ? ['strict'] : qwen && (dual || !!options.resident) ? ['pooled'] : desc?.memory,
                    )}
                  {(!!desc?.kv.length || (options.kv && options.kv !== 'auto')) &&
                    field('kv', 'KV 格式', desc?.kv)}
                  {!museGguf && (!!precisions?.length || (options.precision && options.precision !== 'auto')) &&
                    field('precision', '计算精度', precisions)}
                  {number('chunk', '预填充分块', '自动', maxChunk)}
                  {number(
                    'threads',
                    ['fastnano', 'fastmuse'].includes(model.engine) ? '加载线程' : 'CPU 线程',
                    '自动',
                    maxThreads,
                  )}
                  {((desc?.engram && !(qwen && (dual || model.quant.startsWith('GGUF')))) ||
                    (options.engram && options.engram !== 'auto')) &&
                    field('engram', qwen ? 'N-gram' : 'Engram', desc?.engram)}
                  {(!kvUnavailable && !kvConflict || !!options.resident) && (
                    <div className="lp-kvmem">
                      {number('resident', 'KVMem（GPU 常驻 KV）· tokens', '自动', maxResident)}
                      {quickLengths('resident')}
                      <small>调小可节省显存，较长的历史会用到系统内存，生成速度可能下降。</small>
                    </div>
                  )}
                  {!kvUnavailable && kvConflict && !options.resident && (
                    <small className="lp-kvmem">Qwen4 的 KVMem 需要单卡。请将内存管理设为自动或内存池。</small>
                  )}
                </div>
                {!stacked && desc?.speculative.includes('dflash2') && !methods.includes('dflash2') && (
                  <small>安装匹配的 DFlash2 草稿后可启用该方式。</small>
                )}
                {hy && !vision && !!last?.draft_limit && (
                  <small>DFly2.1 需要单并发，支持单卡或双卡 TP。</small>
                )}
                {nano && options.parallel === 'pp' && <small>流水线并行使用普通解码。</small>}
              </details>
              {legacy.length > 0 && (
                <details>
                  <summary>从旧版预设导入</summary>
                  <div className="lp-presets">
                    {legacy.map((s) => (
                      <div key={s.name}>
                        <button
                          onClick={() => {
                            edit({ ...s.options, ...budget })
                            setName(s.name)
                          }}
                        >
                          {s.name}
                        </button>
                      </div>
                    ))}
                  </div>
                </details>
              )}
            </>
          ))}
        </section>
        <section className="lp-preview" aria-live="polite">
          <div className="fh-row">
            <strong>启动预览</strong>
            <button
              className="fh-text"
              disabled={waiting || !model.supported || !online}
              onClick={() => {
                wait(true)
                fail('')
                select(0)
                refresh((a) => a + 1)
              }}
            >
              <RefreshCw />
              刷新资源
            </button>
          </div>
          {args.blocked ? (
            <div className="lp-message">填写有效参数后自动更新预览。</div>
          ) : waiting ? (
            <div className="lp-message">
              <LoaderCircle className="fh-spin" />
              {changed ? '正在按新资源限制检查启动配置…' : '正在读取权重信息与可用资源…'}
            </div>
          ) : error ? (
            <div className="lp-message" role="alert">
              <strong>{model.supported ? '暂时无法启动' : '请先安装推理引擎'}</strong>
              <span>
                {error.includes('兼容启动') && limitsSummary
                  ? '兼容启动无法应用资源限制。请升级引擎，或手动清除限制后再试。'
                  : error}
              </span>
              {!args.editor && recovery}
            </div>
          ) : mismatch ? (
            <div className="lp-message" role="alert">
              <strong>当前资源无法满足这些设置</strong>
              <span>
                {warnShort('每卡显存', preview.gpu_short_mib)}
                {warnShort('系统内存', preview.host_short_mib)}
                {preview.host_short_mib && !preview.gpu_short_mib
                  ? '建议增加系统内存预算，或分配更多显存以减少内存占用。'
                  : custom
                    ? '建议缩短上下文、降低并发或恢复自动调参。'
                    : '请调整资源限制或释放更多内存。'}
              </span>
              {!args.editor && recovery}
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
                <div className="lp-machine">
                  <strong>
                    {plan.mode === 'hybrid' ? 'CPU + GPU 混合推理' : 'GPU 推理'} · {label(plan.parallel)}
                  </strong>
                  <small>
                    GPU {preview.devices.join(' + ')} ·{' '}
                    {Array.from(
                      new Set(
                        preview.devices.map((id) =>
                          preview.hardware.find((g) => g.id === id)?.name.replace(/^NVIDIA /, ''),
                        ),
                      ),
                    ).join(' / ')}
                  </small>
                </div>
                <div className="lp-summary">
                  <div>
                    上下文<b>{tokens(plan.context)}</b>
                  </div>
                  <div>
                    并发<b>{plan.concurrency}</b>
                  </div>
                  <div>
                    推测解码<b>{draftName(plan)}</b>
                  </div>
                </div>
                <div className="lp-usage">
                  <div>
                    每卡峰值 <b>预计 {gib(plan.estimate_mib.peak)}</b> / {gib(preview.gpu_mib)}
                  </div>
                  <div className="lp-meter">
                    <i style={{ width: (plan.estimate_mib.peak * 100) / preview.gpu_mib + '%' }} />
                  </div>
                  <small>
                    系统内存预计 {gib(plan.estimate_mib.host)} / {gib(preview.host_mib)} · 前缀缓存
                    {plan.prefix_cache ? '开启' : '关闭'}
                    {model.engine === 'fastdsv41' && plan.mode === 'hybrid' &&
                      ' · 专家缓存合计 ' + gib(plan.estimate_mib.expert_cache * preview.devices.length)}
                    {qwen && plan.engram && ' · N-gram ' + (plan.engram === 'cpu' ? '常驻内存' : '按需读取')}
                    {qwen && plan.precision === 'w4a8' && ' · 专家预填充 W4A8'}
                    {museGguf && plan.precision !== 'auto' && ' · 激活 ' + label(plan.precision)}
                  </small>
                </div>
                {plan.resident > 0 && (
                  <div className="lp-kv-impact" role="status">
                    <strong>KVMem · GPU 常驻 {tokens(plan.resident)}</strong>
                    {qwen && plan.memory === 'pooled' && <span>使用单卡内存池，严格模式已关闭。</span>}
                    {impact ? (
                      <span>
                        相比同配置全量 GPU KV，每卡 KV 显存预计节省 {mib(impact.kv_saved_mib)}，
                        {impact.host_delta_mib === 0 ? '系统内存不变' :
                          '系统内存' + (impact.host_delta_mib > 0 ? '增加 ' : '减少 ') + mib(Math.abs(impact.host_delta_mib))}。
                      </span>
                    ) : (
                      <span>每卡 KV 预计占用 {mib(plan.estimate_mib.kv)}。当前没有可对比的全量 KV 方案。</span>
                    )}
                  </div>
                )}
                {draftMode === 'dynamic' && !plan.draft_tokens && (
                  <small className="lp-notice">
                    {methods.length ? '当前资源或布局无法启用推测，本方案使用普通解码。'
                      : '缺少可用草稿或当前配置不支持推测，本方案使用普通解码。'}
                  </small>
                )}
                {plan.draft_mode === 'limited' && (
                  <small className="lp-notice">DSpark 动态选宽需要单并发混推、单卡或双卡 TP，草稿上限为 2 至 7。</small>
                )}
                {plan.speculative === 'dfly' && (
                  <small className="lp-notice">DFly 支持贪心解码。新版引擎在专家位置固定时也支持随机采样，动态交换专家时采样会回到普通解码。</small>
                )}
                {stacked && (
                  <small className="lp-notice">BF16 专家加载为 FP16。当前支持单卡、单并发和严格内存模式。</small>
                )}
                {qwen && model.quant === 'NVFP4' && plan.precision === 'w4a4' && (
                  <small className="lp-notice">
                    专家预填充使用 W4A4，可能影响精度。可在高级参数中改用 W4A8。SM120 默认将适用的投影权重加载为 FP8，原文件保持不变。
                  </small>
                )}
                {(plan.mode === 'hybrid' ||
                  (goal &&
                    (goal.model_limited ||
                      plan.context < goal.context ||
                      plan.concurrency < goal.concurrency))) && (
                  <small className="lp-notice">
                    {goal?.model_limited && '模型最多支持 ' + tokens(goal.context) + ' 上下文。'}
                    {goal &&
                      plan.context < goal.context &&
                      (index === 0 ? '受当前资源与配置限制，' : '此备选方案') +
                        '上下文从 ' +
                        tokens(goal.context) +
                        ' 调整为 ' +
                        tokens(plan.context) +
                        '。'}
                    {goal &&
                      plan.concurrency < goal.concurrency &&
                      '并发从 ' + goal.concurrency + ' 调整为 ' + plan.concurrency + '。'}
                    {plan.mode === 'hybrid' && '部分专家放在系统内存中，速度受 CPU 和内存带宽影响。'}
                  </small>
                )}
                {!entryMode && preview.plans.length > 1 && (
                  <details>
                    <summary>
                      其他方案 <small>{index ? '已选备选 ' + index : '使用推荐方案'}</small>
                    </summary>
                    <div className="lp-choices">
                      {preview.plans.map((p, i) => (
                        <button key={i} aria-pressed={i === index} onClick={() => select(i)}>
                          <b>{i ? '备选 ' + i : '推荐'}</b>
                          <span>
                            {tokens(p.context)} · {p.concurrency} 并发 ·{' '}
                            {draftName(p)}
                          </span>
                          <span>{p.mode === 'hybrid' ? '混推' : 'GPU'}</span>
                        </button>
                      ))}
                    </div>
                  </details>
                )}
                <details>
                  <summary>资源与参数明细</summary>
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
                    {!museGguf && plan.precision !== 'auto' && <span>{label(plan.precision)}</span>}
                  </div>
                  <small>实际占用随驱动、工作区与缓存变化。</small>
                </details>
              </>
            )
          )}

          {(code || command) && (
            <details className="lp-export">
              <summary>启动命令与分享</summary>
              {command && <pre>{command}</pre>}
              <div className="lib-actions">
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
              </div>
            </details>
          )}
        </section>
      </div>
      <div className="lp-foot">
        <small role="status">
          {storageError ? (
            <span role="alert">{storageError}</span>
          ) : issue ? (
            <span role="alert">{issue}</span>
          ) : entryMode ? (
            active?.id === model.id ? (
              '保存不会中断当前服务，下次启动时生效。'
            ) : (
              '未指定的参数将在启动时自动选择。'
            )
          ) : active ? (
            (saved ? '已保存配置。' : '') + '启动将替换正在运行的 ' + active.name + '。'
          ) : index !== 0 ? (
            '备选方案只用于本次启动。'
          ) : saved ? (
            '已保存「' + (name || editing?.name) + '」'
          ) : (
            '直接启动仅本次生效，保存后可重复使用。'
          )}
        </small>
        {saveButton}
        {entryMode ? null : error.includes('兼容启动') && !limitsSummary ? (
          <button className="fh-btn" disabled={disabled || pending || args.blocked} onClick={() => onStart()}>
            兼容启动 · 16K
          </button>
        ) : (
          <button
            className="fh-btn primary"
            disabled={disabled || pending || args.blocked || !plan || (updateBeforeStart && !name.trim())}
            onClick={() => void launch()}
          >
            <Play />
            {status}
          </button>
        )}
      </div>
    </div>
  )
}
