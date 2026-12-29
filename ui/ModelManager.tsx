import { useEffect, useState, type ComponentProps, type ReactNode } from 'react'
import {
  Box,
  ChevronDown,
  Download,
  FileBox,
  FolderCog,
  FolderOpen,
  Info,
  Plus,
  Search,
  ShieldCheck,
  Trash2,
  Unlink,
  Wrench,
  Copy,
  Play,
  RotateCcw,
  ExternalLink,
  HardDrive,
  Gauge,
} from 'lucide-react'
import {
  call,
  type PublishedModel,
  type Advice,
  type LocalModel,
  type MediaModel,
  type LaunchPreset,
} from './api'
import { Downloads, fmt, activeDownload, hasTask } from './Downloads'
import { ModelFit, explanation } from './ModelFit'
import { matchesModel } from './metrics'
import { modelGroups, useMediaFiles } from './EntryPicker'
import './modelManager.css'

const tabs = { managed: '已下载', all: '模型库', download: '下载任务' } as const
export type ModelPage = keyof typeof tabs
type Props = Omit<ComponentProps<typeof Downloads>, 'items'> & {
  tab: ModelPage
  change: (tab: ModelPage) => void
  folder: () => void
  open: (m: LocalModel) => void
  media: (m: MediaModel) => void
  advice?: Advice
  refresh: () => void
  missing: LaunchPreset[]
  forget: (item: LaunchPreset) => void
}
type Weight = LocalModel | MediaModel
type ModelSet = { key: string; name: string; items: Weight[] }
const under = (file: string, dir: string) => file.startsWith(dir + '/') || file.startsWith(dir + '\\')

function modelName(m: LocalModel) {
  if (m.series) return m.series
  if (m.draft) return m.name.split(' · ')[0]
  const suffix = ' ' + m.quant
  return m.name.endsWith(suffix) ? m.name.slice(0, -suffix.length).replace(/ ·$/, '') : m.name
}

function variant(m: LocalModel) {
  if (m.module) return m.module
  return m.draft ? m.name.split(' · ')[1] || '草稿' : m.quant
}

function weightName(m: LocalModel) {
  if (m.draft) return variant(m)
  return !m.quant || m.name.endsWith(m.quant) ? m.name : m.name + ' · ' + m.quant
}

function modelSets(items: Weight[], query = '') {
  const sets = new Map<string, ModelSet>()
  const parents = new Map<string, string>()
  for (const m of items) if (!('group' in m) && m.draft && !m.module) parents.set(m.id, modelName(m))
  for (const m of items) {
    const media = 'group' in m
    const name = media ? m.name : (m.draft_id && parents.get(m.draft_id)) || modelName(m)
    const key = media ? 'media/' + (m.source_id || m.id) : m.engine + '/' + name
    let set = sets.get(key)
    if (!set) {
      set = { key, name, items: [] }
      sets.set(key, set)
    }
    set.items.push(m)
  }
  const q = query.trim()
  const models = [...sets.values()]
  for (const model of models) {
    const rank = (m: Weight) => ('group' in m ? 0 : Number(!!m.download_only) * 2 + Number(!!m.draft))
    model.items.sort((a, b) => rank(a) - rank(b))
  }
  if (!q) return models
  const moduleOnly = ['推测', '推测解码', '推测解码模块', '推测解码草稿', '草稿', '模块'].includes(q)
  return models.flatMap((model) => {
    const matches = model.items.filter((m) => !('group' in m) && (moduleOnly ? m.draft : matchesModel(m, q)))
    if (!matches.length) return []
    const primary = matches.filter((m) => !('group' in m) && !m.draft)
    if (primary.length && !moduleOnly) {
      const drafts = new Set(primary.map((m) => ('group' in m ? undefined : m.draft_id)))
      return [{ ...model, items: model.items.filter((m) => matches.includes(m) || drafts.has(m.id)) }]
    }
    return [{ ...model, items: matches }]
  })
}

function ModelFolder({
  model,
  initial,
  children,
}: {
  model: ModelSet
  initial: boolean
  children: ReactNode
}) {
  const [expanded, toggle] = useState(initial)
  const main = model.items.filter((m) => 'group' in m || !m.draft)
  const extras = model.items.length - main.length
  const summary =
    model.items.length <= 3
      ? model.items.map((m) => ('group' in m ? '' : variant(m))).join(' · ')
      : [main.length && main.length + ' 个版本', extras && extras + ' 个推测模块'].filter(Boolean).join(' · ')
  return (
    <div className="mm-model">
      <button className="mm-family" aria-expanded={expanded} onClick={() => toggle(!expanded)}>
        <ChevronDown />
        <b>{model.name}</b>
        {!expanded && <small>{summary}</small>}
      </button>
      {expanded && <div className="mm-variants">{children}</div>}
    </div>
  )
}

function Section({
  label,
  Icon,
  count,
  children,
  collapsed = false,
}: {
  label: string
  Icon: typeof Box
  count: number
  children: ReactNode
  collapsed?: boolean
}) {
  const [expanded, toggle] = useState(!collapsed)
  if (!count) return null
  return (
    <section className="mm-section" aria-label={label}>
      <button className="mm-group" onClick={() => toggle(!expanded)} aria-expanded={expanded}>
        <Icon />
        <b>{label}</b>
        <span>{count}</span>
        <ChevronDown />
      </button>
      {expanded && children}
    </section>
  )
}

export default function ModelManager({
  info,
  tab,
  change,
  folder,
  open,
  media,
  plan,
  launch,
  configure,
  control,
  disabled,
  remove,
  advice,
  refresh,
  missing,
  forget,
}: Props) {
  const [query, search] = useState('')
  const [compare, setCompare] = useState(false)
  const { files, error, loading } = useMediaFiles(info, tab !== 'download')
  const catalog = tab === 'all'
  const [published, setPublished] = useState<PublishedModel[]>()
  const [catalogError, setCatalogError] = useState('')
  useEffect(() => {
    if (!catalog) return
    const ac = new AbortController()
    setCatalogError('')
    call('model.catalog', null, ac.signal)
      .then((v) => {
        if (!ac.signal.aborted) setPublished(v.items)
      })
      .catch((e) => {
        if (!ac.signal.aborted) setCatalogError(String(e))
      })
    return () => ac.abort()
  }, [catalog])
  const local = [...info.models, ...(info.assets ?? []), ...(info.drafts ?? [])].filter(
    (m) => !(info.engine.attached && m.id === info.engine.id),
  )
  const jobs = local.filter(hasTask)
  const own = (m: Weight) =>
    'group' in m
      ? under(m.file, info.directory)
      : !m.local &&
        (m.managed || m.status === 'installed') &&
        (!m.storage || !info.locations || info.locations.some((s) => s.default && s.id === m.storage))
  const managedPaths = new Set(
    (info.assets ?? []).filter((m) => m.managed || m.status === 'installed').map((m) => m.file),
  )
  const all: Weight[] = [...local, ...files.filter((m) => !managedPaths.has(m.file))]
  const external = all.filter((m) => ('group' in m ? !own(m) : m.local))
  const previous = local.filter((m) => !m.local && (m.managed || m.status === 'installed') && !own(m))
  const downloadable: LocalModel[] = (published ?? []).map((p) => {
    const item = local.find((m) => m.id === p.id)
    if (item?.local && item.engine === 'fasthy4flash' && item.quant !== p.quant) {
      return { ...p, local: true, status: 'invalid', bytes: 0, supported: false }
    }
    if (item && !item.local && item.revision === p.revision) return item
    return { ...p, local: !!item?.local, status: item?.status ?? 'invalid', bytes: 0, supported: false }
  })
  const listed = catalog ? downloadable : all.filter(own)
  function localMedia(m: LocalModel) {
    return (
      catalog &&
      m.status === 'available' &&
      !m.managed &&
      !m.bytes &&
      !m.task &&
      !m.download_only &&
      m.category !== 'text' &&
      files.some((f) => f.group === m.category && f.name === m.series && !f.error)
    )
  }
  const go = (tab: ModelPage) => {
    search('')
    setCompare(false)
    change(tab)
  }
  function action(m: Weight): ReactNode {
    if ('group' in m)
      return (
        <button className="fh-btn" disabled={disabled} onClick={() => media(m)}>
          <Plus />
          新增启动项
        </button>
      )
    if (catalog && m.local) return <small>{m.status === 'installed' ? '已下载' : '文件不可用'}</small>
    if (localMedia(m)) return <small>本地已有</small>
    if (activeDownload(m) || (m.task && m.task.action !== 'download' && m.task.status !== 'done'))
      return (
        <button className="fh-text" onClick={() => go('download')}>
          查看任务
        </button>
      )
    if (m.status === 'installed') {
      if (catalog || m.draft || m.download_only) return <small>已下载</small>
      if (m.category && m.category !== 'text') {
        const source = files.find((f) => f.file === m.file)
        return source ? action(source) : <small>{loading ? '读取中…' : '请检查文件'}</small>
      }
      if (!m.supported)
        return (
          <button className="fh-btn" disabled={disabled} onClick={() => plan(m)}>
            <Download />
            安装引擎
          </button>
        )
      return (
        <button className="fh-btn" disabled={disabled} onClick={() => open(m)}>
          <Plus />
          新增启动项
        </button>
      )
    }
    if (m.status === 'invalid')
      return m.managed ? (
        <button className="fh-btn" disabled={disabled || m.in_use} onClick={() => plan(m, true)}>
          <Wrench />
          修复
        </button>
      ) : (
        <small>文件不可用</small>
      )
    return (
      <button className="fh-btn primary" disabled={disabled || !m.revision} onClick={() => plan(m)}>
        {m.status === 'failed' ? <RotateCcw /> : m.bytes ? <Play /> : <Download />}
        {m.status === 'failed' ? '重试' : m.bytes ? '继续下载' : '下载'}
      </button>
    )
  }
  function row(m: Weight) {
    const text = 'group' in m ? null : m
    const idle =
      text && !text.in_use && !activeDownload(text) && info.engine.id !== m.id && !(catalog && text.local)
    const fit = catalog && !text?.local && advice?.models?.[m.id]
    const record = catalog && text && !text.local && advice?.support?.[m.id]
    const status = record && record.revision === text?.revision ? record.status : undefined
    const label = status === 'verified' ? '已验证' : status === 'incompatible' ? '硬件不兼容' : '实验性'

    return (
      <div className="mm-row" key={m.id}>
        <details>
          <summary title="查看详情" aria-label={m.name + ' · 查看详情'}>
            <Info />
            {text ? (
              <span className="mm-weight">
                <span className="mm-role">{text.draft ? '推测解码' : '主模型'}</span>
                <span>{weightName(text)}</span>
              </span>
            ) : (
              <span>{m.name}</span>
            )}
            <small>
              {[
                status && label,
                text?.download_only && '仅下载',
                text?.draft && text.quant && !text.module?.includes(text.quant) && text.quant,
                text?.size && fmt(text.size),
              ]
                .filter(Boolean)
                .join(' · ')}
            </small>
          </summary>
          <div className="mm-details">
            {catalog && text?.intro && <p>{text.intro}</p>}
            {text?.download_only && <p>此版本仅提供权重下载，当前 Hub 不支持直接启动。</p>}
            {status === 'verified' && (
              <p>
                Linux SM120 已用此版本完成{text?.draft ? '配套推测生成' : '完整权重问答'}。启动前仍会检查可用资源。
              </p>
            )}
            {status === 'experimental' && <p>当前组合尚未通过完整生成验证。</p>}
            {status === 'incompatible' && !fit && <p>当前显卡与已安装的引擎不匹配。</p>}
            {fit && <p>{explanation(fit)}</p>}
            {!catalog && <p>{m.file}</p>}
            {m.error && <p className="fh-error">{m.error}</p>}
            <div className="mm-actions">
              {text && localMedia(text) && (
                <button className="fh-action" disabled={disabled} onClick={() => plan(text)}>
                  <Copy />
                  另存一份到模型库
                </button>
              )}
              {text?.repo && (
                <a href={'https://www.modelscope.cn/models/' + text.repo} target="_blank" rel="noreferrer">
                  ModelScope{catalog && ' · ' + text.repo} <ExternalLink />
                </a>
              )}
              {idle && text.revision && (text.status === 'installed' || text.managed) && (
                <button className="fh-action" disabled={disabled} onClick={() => control('model.verify', text)}>
                  <ShieldCheck />
                  校验文件
                </button>
              )}
              {idle && text.imported && (
                <button className="fh-action danger" disabled={disabled} onClick={() => remove(text)}>
                  <Unlink />
                  取消关联
                </button>
              )}
              {idle && text.managed && (
                <button className="fh-action danger" disabled={disabled} onClick={() => remove(text)}>
                  <Trash2 />
                  移除模型
                </button>
              )}
            </div>
          </div>
        </details>
        <div className="mm-action">{action(m)}</div>
      </div>
    )
  }
  const renderSet = (model: ModelSet, index: number) => {
    const first = model.items[0]
    if ('group' in first) return row(first)
    return (
      <ModelFolder key={model.key} model={model} initial={!!query.trim() || (!catalog && index === 0)}>
        {model.items.map(row)}
      </ModelFolder>
    )
  }
  const onlyExternal = tab === 'managed' && !listed.length && !previous.length && external.length > 0
  const models = modelSets(onlyExternal ? external : listed, catalog ? query : '')
  const otherDownloads = modelSets(previous)
  const associated = modelSets(onlyExternal ? [] : external)
  const empty =
    tab === 'download'
      ? !jobs.length
      : catalog
        ? !!published && !models.length
        : !listed.length && !previous.length && !external.length
  return (
    <div className="mm">
      <div className="lib-heading lib-home-title">
        <h1>模型管理</h1>
        {info.locations && (
          <button className="fh-btn" title={info.directory} disabled={disabled} onClick={folder}>
            <FolderCog />
            模型库文件夹
          </button>
        )}
      </div>
      <nav className="fh-tabs" aria-label="模型管理">
        {(Object.keys(tabs) as ModelPage[]).map((k) => (
          <button
            key={k}
            className={tab === k ? 'selected' : ''}
            aria-current={tab === k ? 'page' : undefined}
            onClick={() => go(k)}
          >
            {tabs[k]}
          </button>
        ))}
      </nav>
      {catalog && (
        <div className="mm-filter">
          <label className="fh-search">
            <Search />
            <input
              type="search"
              value={query}
              onChange={(e) => search(e.target.value)}
              placeholder="搜索模型、精度或推测解码模块"
            />
          </label>
          {info.guided && (
            <button className="fh-text" aria-expanded={compare} onClick={() => setCompare(!compare)}>
              <Gauge />
              硬件适配
            </button>
          )}
        </div>
      )}
      {catalog && compare && <ModelFit info={info} advice={advice} refresh={refresh} select={search} />}
      {catalog && catalogError && <p className="fh-error">{catalogError}</p>}
      {info.downloads?.error && <p className="fh-error">{info.downloads.error}</p>}
      {empty && (tab !== 'managed' || !loading) && (
        <section className="mm-empty">
          {tab === 'download' ? <Download /> : <FileBox />}
          <b>
            {tab === 'download'
              ? '暂无下载任务'
              : catalog
                ? query
                  ? '没有匹配的模型'
                  : '暂无可下载的模型'
                : '模型库里还没有下载的模型'}
          </b>
          {catalog ? (
            query && (
              <button className="fh-text" onClick={() => search('')}>
                清除搜索
              </button>
            )
          ) : (
            <button className="fh-btn primary" onClick={() => go('all')}>
              浏览模型库
            </button>
          )}
        </section>
      )}
      {tab === 'download'
        ? !!jobs.length && (
            <Downloads
              items={jobs}
              info={info}
              control={control}
              disabled={disabled}
              plan={plan}
              remove={remove}
              launch={launch}
              configure={configure}
            />
          )
        : modelGroups.map(({ kind, label, Icon }) => {
            const items = models.filter(
              ({ items: [m] }) => ('group' in m ? m.group : (m.category ?? 'text')) === kind,
            )
            return (
              <Section key={tab + kind + !!query.trim()} label={label} Icon={Icon} count={items.length}>
                {items.map(renderSet)}
              </Section>
            )
          })}
      {tab === 'managed' && (
        <>
          {error && <p className="fh-error">{error}</p>}
          <Section label="其他下载位置" Icon={HardDrive} count={otherDownloads.length} collapsed>
            {otherDownloads.map(renderSet)}
          </Section>
          <Section label="本地模型" Icon={FolderOpen} count={associated.length} collapsed>
            {associated.map(renderSet)}
          </Section>
          <Section label="缺少模型的启动项" Icon={FileBox} count={missing.length} collapsed>
            {missing.map((p) => (
              <div className="mm-missing" key={JSON.stringify([p.id, p.name])}>
                {p.name}
                <button className="fh-action danger" disabled={disabled} onClick={() => forget(p)}>
                  <Trash2 />
                  删除启动项
                </button>
              </div>
            ))}
          </Section>
        </>
      )}
    </div>
  )
}
