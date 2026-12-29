import { useState, useEffect } from 'react'
import { Play, Square, ArrowUpRight, LoaderCircle, Save, PanelsTopLeft } from 'lucide-react'
import {
  call,
  type StudioState,
  type MediaAgent,
  type MediaModel,
  type MediaEdit,
  type MediaOptions,
  type MediaPreview,
} from './api'
import { resourceSummary, resourceLimits, nextTitle } from './launchResources'
import { useLaunchArgs } from './LaunchArgs'
import { EntryCard } from './Library'
import './media.css'
import './launch.css'

const gib = (mib: number) => Number((mib / 1024).toFixed(1)) + ' GiB'
const message = (e: unknown) => String(e).replace(/^Error: /, '')
function primaryTool(m: MediaModel) {
  return m.capabilities[0].replace('.', '_')
}
function toolStatus(agent: MediaAgent, textReady: boolean, model: MediaModel) {
  if (agent.error) return agent.error
  switch (agent.status) {
    case 'external':
      return '当前使用管理员配置的工具，请在运行管理中检查路由。'
    case 'no_host':
      return 'FastAgent 需要在 Linux 节点启用 Agent 工作区。'
    case 'no_agent':
    case 'upgrade':
      return '请在 Agent 版本管理中安装并选择支持媒体工具的 FastAgent。'
    case 'checking':
      return '正在为 FastAgent 检查工具…'
  }
  if (!agent.tools.includes(primaryTool(model))) return 'FastAgent 暂未发现工具，请检查运行管理中的环境诊断。'
  return textReady
    ? 'FastAgent 已接入 · 首次生成需加载权重'
    : '工具已注册，启动文本模型后可在 FastAgent 使用。'
}
export function MediaEditor({
  item,
  models,
  online,
  refresh,
  close,
}: {
  item: MediaEdit
  models: MediaModel[]
  online: boolean
  refresh: (v: StudioState) => void
  close: () => void
}) {
  const { model, create, duplicate } = item
  const qwen = model.engine === 'fastqwenimage'
  const world = model.group === 'world'
  const magi = model.engine === 'fastmagi2'
  const image = model.group === 'image'
  const [title, setTitle] = useState(() =>
    create
      ? nextTitle(
          duplicate ? model.title + ' 副本' : model.name,
          models.filter((m) => m.source_id === model.source_id).map((m) => m.title),
        )
      : model.title,
  )
  const [options, set] = useState<MediaOptions>(() => (create && !duplicate ? {} : model.options))
  const args = useLaunchArgs(model.id, options, edit, !!item.resources, true)
  const { resources } = args
  const [preview, show] = useState<MediaPreview>()
  const [checking, wait] = useState(true)
  const [busy, lock] = useState(false)
  const [error, fail] = useState('')
  const [saveError, report] = useState('')
  const devices = options.devices ?? []
  const live = !create && models.some((m) => m.id === model.id && m.status !== 'idle')
  const changed =
    JSON.stringify(resourceLimits(options)) !==
    JSON.stringify(resourceLimits(create && !duplicate ? {} : model.options))
  useEffect(() => {
    const controller = new AbortController()
    const timer = setTimeout(async () => {
      try {
        const value = await call('media.plan', { id: model.id, options, create }, controller.signal)
        if (!controller.signal.aborted) show(value)
      } catch (e) {
        if (!controller.signal.aborted) fail(message(e))
      } finally {
        if (!controller.signal.aborted) wait(false)
      }
    }, 180)
    return () => {
      clearTimeout(timer)
      controller.abort()
    }
  }, [model.id, options, create])
  function edit(o: MediaOptions) {
    wait(true)
    fail('')
    report('')
    set(o)
  }
  async function save() {
    if (busy || args.blocked || !title.trim()) return
    lock(true)
    try {
      const data = await call('media.save', { id: model.id, title: title.trim(), options, create })
      refresh(data)
      close()
    } catch (e) {
      report(message(e))
    } finally {
      lock(false)
    }
  }
  const plan = !checking && !error && preview?.plan
  const issue = error || (!checking && preview?.error)
  const canSave = !checking && !error && preview?.can_save
  const field = (name: 'gpu_mib' | 'host_mib', title: string, placeholder: number) => (
    <label>
      {title} · GiB
      <input
        type="number"
        min="0"
        step="0.5"
        value={options[name] ? Number(options[name]) / 1024 : ''}
        placeholder={'自动 · ' + gib(placeholder)}
        onChange={(e) => edit({ ...options, [name]: Number(e.target.value) * 1024 })}
      />
    </label>
  )
  return (
    <div className="md-editor">
      <div className="lp-heading">
        <strong>{model.name}</strong>
      </div>
      <label className="lp-config-name">
        启动项名称
        <input
          aria-label="启动项名称"
          maxLength={64}
          value={title}
          onChange={(e) => {
            setTitle(e.target.value)
            report('')
          }}
        />
      </label>
      {args.picker}
      {args.editor ||
        (resources ? (
          <>
            <div className="md-select" role="group" aria-label="选择显卡">
              <button
                aria-pressed={!devices.length}
                onClick={() => edit({ ...options, parallel: null, devices: [] })}
              >
                自动选卡
              </button>
              {[...new Set([...(preview?.gpus.map((g) => g.id) ?? []), ...devices])]
                .sort((a, b) => a - b)
                .map((id) => {
                  const g = preview?.gpus.find((g) => g.id === id),
                    checked = devices.includes(id)
                  return (
                    <button
                      key={id}
                      title={g?.name}
                      aria-pressed={checked}
                      disabled={!checked && devices.length === 2}
                      onClick={() =>
                        edit({
                          ...options,
                          parallel: null,
                          devices: checked ? devices.filter((x) => x !== id) : [...devices, id],
                        })
                      }
                    >
                      GPU {id}
                      <small>{g ? '可用 ' + gib(g.available) : '不可用'}</small>
                    </button>
                  )
                })}
            </div>
            <div className="md-fields">
              {field('gpu_mib', '每卡显存', model.target_mib)}
              {field('host_mib', '系统内存', model.host_default_mib)}
            </div>
            <p>
              {magi
                ? '需要 SM80 或更新显卡。显存按可用量预留，双卡使用专家并行。系统内存留空时自动管理，手动设置时扣除 2 GiB 后用于专家缓存，实际占用还包括工作区。'
                : world
                  ? '预算仅用于规划。首次创建世界时会加载权重，并根据空闲显存决定常驻量。'
                  : qwen
                    ? '仅用于规划，实际用量随画幅变化。自动优先预留 36 GiB，余量较少时按分阶段加载估算。'
                    : '预算将传给引擎。较小的预算可能降低速度，大画幅或长视频可能超出预算。'}
            </p>
            {changed && (
              <div className="lp-reminder">
                <span>资源限制已更改，建议核对启动配置。</span>
                <button className="fh-text" onClick={() => args.select('form')}>
                  调整启动配置
                </button>
              </div>
            )}
          </>
        ) : (
          <>
            <div className="md-fields">
              <label>
                FastAgent 工具
                <select
                  value={options.generate_only ? 'generate' : 'all'}
                  onChange={(e) => edit({ ...options, generate_only: e.target.value === 'generate' })}
                >
                  <option value="all">
                    {image
                      ? '生成与编辑图片'
                      : world
                        ? '创建世界与移动视角'
                        : magi
                          ? '生成视频与首帧动画'
                          : '生成视频与首尾帧动画'}
                  </option>
                  <option value="generate">
                    {image ? '仅生成图片' : world ? '仅创建世界' : '仅生成视频'}
                  </option>
                </select>
              </label>
              {!qwen && !world && !magi && (
                <>
                  <label>
                    VAE 精度
                    <select
                      value={options.vae_precision ?? ''}
                      onChange={(e) =>
                        edit({
                          ...options,
                          vae_precision: (e.target.value as MediaOptions['vae_precision']) || null,
                        })
                      }
                    >
                      <option value="">自动</option>
                      {!image && <option value="fp16">FP16</option>}
                      <option value="bf16">BF16</option>
                      <option value="fp32">FP32</option>
                    </select>
                  </label>
                  <label>
                    双卡并行
                    <select
                      disabled={devices.length !== 2}
                      value={options.parallel ?? ''}
                      onChange={(e) =>
                        edit({ ...options, parallel: (e.target.value as MediaOptions['parallel']) || null })
                      }
                    >
                      <option value="">自动</option>
                      <option value="tp">张量并行 (TP)</option>
                      <option value="sp">序列并行 (SP)</option>
                    </select>
                  </label>
                </>
              )}
            </div>
            <p>
              {!qwen && !world && !magi && devices.length !== 2
                ? '在资源限制中选择两张显卡后可以指定并行方式。'
                : ''}
              分辨率和生成步数由每次请求决定。
            </p>
          </>
        ))}
      <div className="md-preview" aria-live="polite">
        {args.blocked ? (
          <p>填写有效参数后自动更新预览。</p>
        ) : plan ? (
          <>
            <strong>{resourceSummary(plan)}</strong>
            <p>
              {qwen && plan.gpu_mib < model.target_mib ? '按分阶段加载预估。' : ''}
              {live ? '保存不会中断当前服务，更改将在下次启动时生效。' : '启动时重新核对可用资源。'}
            </p>
          </>
        ) : issue ? (
          <p role="alert">
            {issue}
            {canSave && ' 可以先保存，释放资源后再启动。'}
          </p>
        ) : (
          <p>正在检查可用资源…</p>
        )}
      </div>
      <div className="lp-foot">
        <small role="status">{saveError && <span role="alert">{saveError}</span>}</small>
        <button className="fh-btn" disabled={busy} onClick={close}>
          取消
        </button>
        <button
          className="fh-btn primary"
          disabled={!online || busy || args.blocked || !canSave || !title.trim()}
          onClick={save}
        >
          {busy ? <LoaderCircle className="fh-spin" /> : <Save />}
          {create ? '保存启动项' : '保存修改'}
        </button>
      </div>
    </div>
  )
}
export default function MediaLibrary({
  data,
  textReady,
  disabled,
  refresh,
  open,
  workbench,
  remove,
}: {
  data: NonNullable<StudioState['media']>
  textReady: boolean
  disabled: boolean
  refresh: (v: StudioState) => void
  open: (item: MediaEdit) => void
  workbench: (model: MediaModel) => void
  remove: (model: MediaModel) => void
}) {
  const [busy, lock] = useState(false)
  const [error, report] = useState('')
  async function change(m: MediaModel) {
    if (busy) return
    lock(true)
    report('')
    try {
      refresh(await call(m.status === 'idle' ? 'media.start' : 'media.stop', { id: m.id }))
    } catch (e) {
      report(message(e))
    } finally {
      lock(false)
    }
  }
  return (
    <>
      {(error || data.error) && (
        <div role="alert" className="lib-warning">
          {error || data.error}
        </div>
      )}
      {data.models.map((m) => {
        const live = m.status !== 'idle',
          ready = m.status === 'ready'
        const other = data.models.find((o) => o.id !== m.id && o.group === m.group && o.status !== 'idle')
        const agent =
          ready &&
          textReady &&
          data.agent.status === 'configured' &&
          data.agent.tools.includes(primaryTool(m))
        const o = m.options
        const config = [
          m.engine === 'fastnomas'
            ? o.generate_only
              ? '仅创建世界'
              : '创建世界与移动视角'
            : m.group === 'image'
              ? o.generate_only
                ? '仅生成图片'
                : '图片生成与编辑'
              : o.generate_only
                ? '仅生成视频'
                : m.engine === 'fastmagi2'
                  ? '视频生成与首帧动画'
                  : '视频生成与首尾帧动画',
          o.vae_precision && 'VAE ' + o.vae_precision.toUpperCase(),
          o.parallel?.toUpperCase(),
        ]
          .filter(Boolean)
          .join(' · ')
        const note =
          m.error ||
          (!m.supported
            ? '请先安装匹配的引擎。'
            : ready
              ? toolStatus(data.agent, textReady, m)
              : other
                ? '请先停止「' + other.title + '」再启动该项。'
                : '')
        return (
          <EntryCard
            key={m.id}
            group={m.group}
            model={m.name}
            title={m.title}
            status={m.status}
            changed={m.pending_changes}
            disabled={disabled || busy}
            note={note}
            limits={resourceSummary(m.pending_changes ? o : (m.plan ?? o))}
            summary={config}
            edit={(resources) => open({ model: m, create: false, resources })}
            copy={() => open({ model: m, create: true, duplicate: true })}
            remove={!live ? () => remove(m) : undefined}
            actions={
              <>
                <button className={'fh-btn' + (ready ? ' primary' : '')} onClick={() => workbench(m)}>
                  <PanelsTopLeft />
                  工作台
                </button>
                {agent && (
                  <a className="fh-btn" href="#agents/fastagent">
                    打开 FastAgent
                    <ArrowUpRight />
                  </a>
                )}
                <button
                  className={'fh-btn' + (live ? '' : ' primary')}
                  disabled={
                    disabled || busy || m.status === 'stopping' || (!live && (!m.supported || !!other))
                  }
                  onClick={() => change(m)}
                >
                  {live ? <Square /> : <Play />}
                  {ready ? '停止' : m.status === 'stopping' ? '正在停止' : live ? '取消启动' : '启动'}
                </button>
              </>
            }
          />
        )
      })}
    </>
  )
}
