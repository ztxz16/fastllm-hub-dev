import { useEffect, useState, type ReactNode } from 'react'
import {
  ArrowRight,
  Blocks,
  Box,
  Check,
  Copy,
  Download,
  FileDown,
  Film,
  Orbit,
  Image as ImageIcon,
  Plus,
  Trash2,
  FolderCog,
  LoaderCircle,
  MessageSquare,
  Pencil,
  Search,
  Settings2,
  SlidersHorizontal,
  Play,
  Square,
} from 'lucide-react'
import {
  call,
  fixedLaunchOptions,
  type LaunchPreset,
  type LaunchOptions,
  type LocalModel,
  type StudioState,
} from './api'
import { TransferProgress } from './Downloads'
import { draftName, resourceSummary } from './launchResources'
import './library.css'

export function useLaunchPresets(visible: boolean, online: boolean) {
  const [presets, set] = useState<LaunchPreset[]>([])
  const [loaded, markLoaded] = useState(false)
  const [error, fail] = useState('')
  const [revision, refresh] = useState(0)
  useEffect(() => {
    if (!visible || !online) return
    const request = new AbortController()
    call('preset.list', {}, request.signal)
      .then(({ presets }) => {
        if (!request.signal.aborted) {
          set(presets)
          markLoaded(true)
          fail('')
        }
      })
      .catch((e) => {
        if (!request.signal.aborted) fail(String(e))
      })
    const sync = () => {
      if (!document.hidden) refresh((n) => n + 1)
    }
    document.addEventListener('visibilitychange', sync)
    return () => {
      request.abort()
      document.removeEventListener('visibilitychange', sync)
    }
  }, [visible, online, revision])
  function update(p: LaunchPreset, previous?: string) {
    set((list) => {
      const pos = list.findIndex((v) => v.id === p.id && v.name === (previous || p.name))
      return pos < 0 ? [...list, p] : list.map((v, i) => (i === pos ? p : v))
    })
    refresh((n) => n + 1)
  }
  return { presets, loaded, error, update, reload: () => refresh((n) => n + 1) }
}

const profiles = { auto: '高速', chat: '高速', agent: '高速', long: '长上下文', api: '多并发' }
const tokens = (v: number) => (v === 1048576 ? '1M' : v % 1024 ? v.toLocaleString() : v / 1024 + 'K')
function summary(o: LaunchOptions) {
  return [
    profiles[o.profile ?? 'auto'],
    o.context ? tokens(o.context) + ' 上下文' : '',
    o.resident ? 'KVMem ' + tokens(o.resident) : '',
    o.concurrency ? o.concurrency + ' 并发' : '',
    o.vision === 'on' ? '图片理解' : '',
    o.speculative && o.speculative !== 'auto'
      ? o.speculative === 'off'
        ? '关闭推测'
        : o.speculative.toUpperCase()
      : '',
  ]
    .filter(Boolean)
    .join(' · ')
}

export function optionsKey(options: LaunchOptions) {
  return JSON.stringify(Object.entries(fixedLaunchOptions(options)).sort(([a], [b]) => a.localeCompare(b)))
}

export type LaunchEntry = { model: LocalModel; preset?: LaunchPreset }

export function EntryCard({
  title,
  model,
  group = 'text',
  status = 'idle',
  summary,
  limits,
  note,
  actions,
  edit,
  copy,
  remove,
  disabled,
  changed,
}: {
  title: string
  model: string
  group?: 'text' | 'image' | 'video' | 'world'
  status?: string
  summary: string
  limits: string
  note?: ReactNode
  actions: ReactNode
  edit?: (resources: boolean) => void
  copy?: () => void
  remove?: () => void
  disabled: boolean
  changed?: boolean
}) {
  const Icon = group === 'image' ? ImageIcon : group === 'video' ? Film : group === 'world' ? Orbit : Box
  const live = status !== 'idle'
  return (
    <section className={'lib-model lib-item' + (live ? ' current' : '')} aria-label={title}>
      <div className="li-main">
        <span className={'lib-symbol li-' + group}>
          <Icon />
        </span>
        <div className="lib-name">
          <div className="li-heading">
            <h2>{title}</h2>
            {live && (
              <span className={'fh-badge ' + (status === 'ready' ? 'on' : 'wait')}>
                <i />
                {status === 'ready' ? '运行中' : status === 'stopping' ? '正在停止' : '正在启动'}
              </span>
            )}
            {changed && <span className="li-next">更改将在下次启动生效</span>}
          </div>
          {title !== model && <p>{model}</p>}
        </div>
        <div className="li-actions">{actions}</div>
      </div>
      {edit && (
        <div className="li-options">
          <button aria-label="启动配置" disabled={disabled} onClick={() => edit(false)}>
            <Settings2 />
            <span>
              <b>启动配置</b>
              <small>{summary}</small>
            </span>
          </button>
          <button aria-label="资源限制" disabled={disabled} onClick={() => edit(true)}>
            <SlidersHorizontal />
            <span>
              <b>资源限制</b>
              <small>{limits || '自动选卡 · 显存和内存自动'}</small>
            </span>
          </button>
          <div className="li-tools" role="group" aria-label={title + ' 的操作'}>
            <button
              className="fh-action"
              title="编辑启动项"
              aria-label={'编辑启动项 ' + title}
              disabled={disabled}
              onClick={() => edit(false)}
            >
              <Pencil />
              编辑
            </button>
            {copy && (
              <button
                className="fh-action"
                aria-label={'复制启动项 ' + title}
                title="复制为新启动项"
                disabled={disabled}
                onClick={copy}
              >
                <Copy />
                复制
              </button>
            )}
            {remove && (
              <button
                className="fh-action danger"
                aria-label={'删除启动项 ' + title}
                title="删除启动项，保留模型文件"
                disabled={disabled}
                onClick={remove}
              >
                <Trash2 />
                删除
              </button>
            )}
          </div>
        </div>
      )}
      {note && <div className="li-note">{note}</div>}
    </section>
  )
}

export function LibraryHome({
  info,
  presets,
  manage,
  share,
  findConfig,
  add,
  start,
  configure,
  copy,
  remove,
  stop,
  chat,
  agents,
  disabled,
  queue,
  planning,
  install,
  online,
  media,
  loaded,
}: {
  info: StudioState
  presets: LaunchPreset[]
  manage: (tab: 'managed' | 'download') => void
  share: () => void
  findConfig: () => void
  add: () => void
  start: (item: LaunchEntry) => void
  configure: (item: LaunchEntry, resources?: boolean) => void
  copy: (item: LaunchEntry) => void
  remove: (p: LaunchPreset) => void
  stop: (m: LocalModel) => void
  chat: () => void
  agents: () => void
  disabled: boolean
  online: boolean
  loaded: boolean
  queue?: LocalModel
  planning?: LaunchEntry
  install: (m: LocalModel) => void
  media?: ReactNode
}) {
  const { engine } = info
  const current = info.models.find((m) => m.id === engine.id)
  const ready = engine.status === 'ready'
  const entries: LaunchEntry[] = []
  for (const preset of presets) {
    const model = info.models.find((m) => m.id === preset.id && m.status === 'installed')
    if (model && !(engine.attached && engine.id === model.id)) entries.push({ model, preset })
  }
  const running =
    current &&
    (engine.preset
      ? entries.find((e) => e.model.id === current.id && e.preset?.name === engine.preset)
      : undefined)
  if (current && !running) entries.unshift({ model: current })
  const any = entries.length || info.media?.models.length
  return (
    <>
      <div className="lib-heading lib-home-title">
        <h1>启动项</h1>
        <div className="lib-actions li-launch-tools">
          <button className="fh-btn" onClick={findConfig}>
            <Search />
            查找配置
          </button>
          <button className="fh-btn" disabled={!online} onClick={share}>
            <FileDown />
            导入配置码
          </button>
          <button className="fh-btn" onClick={() => manage('managed')}>
            <FolderCog />
            模型管理
          </button>
          <button className="fh-btn primary" disabled={!online} onClick={add}>
            <Plus />
            新增启动项
          </button>
        </div>
      </div>
      {queue && (
        <div className="lib-queue">
          <LoaderCircle className="fh-spin" />
          <div className="lib-name">
            {queue.name}
            <TransferProgress m={queue} />
          </div>
          <button className="fh-text" onClick={() => manage('download')}>
            查看任务
            <ArrowRight />
          </button>
        </div>
      )}
      {!any && loaded && (
        <section className="lib-empty">
          <span className="lib-symbol">
            <Box />
          </span>
          <h2>添加第一个启动项</h2>
          <p>选择一个模型，或直接在此页粘贴速度图、配置码或分享链接。</p>
          <div className="lib-actions">
            <button className="fh-btn primary" disabled={!online} onClick={add}>
              <Plus />
              选择模型
            </button>
          </div>
        </section>
      )}
      <div className="lib-stack">
        {entries.map((item) => {
          const { model: m, preset: p } = item
          const live = m.id === engine.id && (!p || item === running)
          const attached = live && engine.attached
          const changed =
            live && ready && !!p && !!engine.options && optionsKey(p.options) !== optionsKey(engine.options)
          const limits = resourceSummary(p?.options ?? engine.options)
          const checking = planning?.model.id === m.id && planning.preset?.name === p?.name
          const actual =
            live &&
            ready &&
            [
              engine.context ? tokens(engine.context) + ' 上下文' : '',
              engine.concurrency ? engine.concurrency + ' 并发' : '',
              engine.plan && draftName(engine.plan),
              engine.device,
            ]
              .filter(Boolean)
              .join(' · ')
          const title = p?.name ?? m.name
          const state = attached ? '本机推理服务' : p ? '当前运行' : '临时启动'
          return (
            <EntryCard
              key={JSON.stringify([m.id, p?.name])}
              title={title}
              model={m.name}
              status={live ? engine.status : 'idle'}
              changed={changed}
              summary={summary(p?.options ?? engine.options ?? {})}
              limits={limits}
              note={actual ? state + ' · ' + actual : !m.supported ? '安装匹配的引擎后即可启动。' : undefined}
              disabled={disabled}
              edit={attached ? undefined : (resources) => configure(item, resources)}
              copy={p && !attached ? () => copy(item) : undefined}
              remove={p && !live ? () => remove(p) : undefined}
              actions={
                live ? (
                  <>
                    {ready && (
                      <>
                        <button className="fh-btn" onClick={agents}>
                          <Blocks />
                          Agent
                        </button>
                        <button className="fh-btn primary" onClick={chat}>
                          <MessageSquare />
                          开始对话
                        </button>
                      </>
                    )}
                    <button
                      className="fh-btn"
                      disabled={!online || !!planning || engine.status === 'stopping' || (ready && disabled)}
                      onClick={() => stop(m)}
                    >
                      <Square />
                      {attached ? '断开连接' : ready ? '停止' : '取消启动'}
                    </button>
                  </>
                ) : !m.supported ? (
                  <button className="fh-btn primary" disabled={disabled} onClick={() => install(m)}>
                    <Download />
                    安装引擎
                  </button>
                ) : (
                  <button className="fh-btn primary" disabled={disabled} onClick={() => start(item)}>
                    {checking ? <LoaderCircle className="fh-spin" /> : <Play />}
                    {checking ? '检查中…' : engine.id ? '切换启动' : '启动'}
                  </button>
                )
              }
            />
          )
        })}
        {media}
      </div>
    </>
  )
}

export function RunningModels({
  info,
  close,
  library,
  children,
}: {
  info: StudioState
  close: () => void
  library: () => void
  children?: ReactNode
}) {
  const active = info.engine.status === 'ready' && info.models.find((m) => m.id === info.engine.id)
  return (
    <>
      {active ? (
        <button className="fh-choice" onClick={close}>
          <Box />
          <div className="lib-name">
            <strong>{active.name}</strong>
            <p>运行中 · 对话与 Agent 共用</p>
          </div>
          <Check />
        </button>
      ) : (
        <p>
          {info.engine.status === 'idle'
            ? '尚未启动模型，请先到模型库启动。'
            : '模型正在启动或停止，请稍候。'}
        </p>
      )}
      {active && children}
      <button className="fh-choice" onClick={library}>
        <Box />
        {active ? '前往模型库切换模型' : '前往模型库'}
        <ArrowRight />
      </button>
    </>
  )
}
