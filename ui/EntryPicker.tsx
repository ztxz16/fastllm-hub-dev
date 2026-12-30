import { useState, useEffect } from 'react'
import {
  Box,
  Image as ImageIcon,
  Film,
  Orbit,
  ChevronRight,
  FolderOpen,
  Download,
  FileDown,
  Library,
  LoaderCircle,
} from 'lucide-react'
import { call, type LocalModel, type MediaModel, type StudioState } from './api'
import { fmt } from './Downloads'

export const modelGroups = [
  { kind: 'text', label: '文本对话', Icon: Box },
  { kind: 'image', label: '图片生成', Icon: ImageIcon },
  { kind: 'video', label: '视频生成', Icon: Film },
  { kind: 'world', label: '世界模型', Icon: Orbit },
] as const

export function useMediaFiles(info: StudioState, enabled = true) {
  const [found, set] = useState<MediaModel[]>([])
  const [error, fail] = useState('')
  const [loading, wait] = useState(!!info.media)
  const withMedia = enabled && !!info.media
  const installed = info.assets
    ?.filter((m) => m.category !== 'text' && !m.download_only && m.status === 'installed')
    .map((m) => m.id)
    .join(',')
  useEffect(() => {
    if (!withMedia) return
    const ac = new AbortController()
    wait(true)
    fail('')
    call('media.sources', null, ac.signal)
      .then((v) => {
        if (!ac.signal.aborted) set(v.sources)
      })
      .catch((e) => {
        if (!ac.signal.aborted) fail(String(e))
      })
      .finally(() => {
        if (!ac.signal.aborted) wait(false)
      })
    return () => ac.abort()
  }, [withMedia, info.directory, installed])
  const files = new Map<string, MediaModel>()
  for (const m of [...found, ...(info.media?.models ?? [])]) files.set(m.source_id || m.file, m)
  return { files: [...files.values()], loading, error }
}

export default function EntryPicker({
  info,
  text,
  media,
  download,
  local,
  share,
  community,
}: {
  info: StudioState
  text: (model: LocalModel) => void
  media: (model: MediaModel) => void
  download: () => void
  local: () => void
  share: () => void
  community: () => void
}) {
  const { files, loading, error } = useMediaFiles(info)
  const [query, search] = useState('')
  const sources = info.models.filter(
    (m) => m.status === 'installed' && !(info.engine.attached && m.id === info.engine.id),
  )
  const matches = (m: LocalModel | MediaModel) =>
    [m.name, m.file].join(' ').toLowerCase().includes(query.trim().toLowerCase())
  const models = [...sources, ...files].filter(matches)
  const unique = new Set<string>()
  const repeated = new Set<string>()
  for (const m of models) {
    if (unique.has(m.name)) repeated.add(m.name)
    unique.add(m.name)
  }
  return (
    <div className="li-pick">
      {sources.length + files.length > 6 && (
        <input
          type="search"
          aria-label="搜索可用模型"
          placeholder="搜索模型或目录"
          value={query}
          onChange={(e) => search(e.target.value)}
        />
      )}
      {modelGroups.map(({ kind, label, Icon }) => {
        const items = models.filter((m) => ('group' in m ? m.group : 'text') === kind)
        if (!items.length) return null
        return (
          <section key={kind} aria-label={label} className="li-files">
            <h3>
              <span className={'li-' + kind}>
                <Icon />
              </span>
              {label}
            </h3>
            {items.map((m) => {
              const isMedia = 'group' in m
              return (
                <button
                  className="li-file"
                  key={m.id}
                  onClick={() => (isMedia ? media(m) : text(m))}
                  title={m.file}
                >
                  <span className="lib-name">
                    <strong>{m.name}</strong>
                    <small>
                      {[!isMedia && m.size ? fmt(m.size) : '', !m.supported ? '尚未安装引擎' : '']
                        .filter(Boolean)
                        .join(' · ')}
                    </small>
                    {repeated.has(m.name) && <small>{m.file}</small>}
                  </span>
                  <ChevronRight />
                </button>
              )
            })}
          </section>
        )
      })}
      {loading ? (
        <p>
          <LoaderCircle className="fh-spin" /> 正在读取媒体模型…
        </p>
      ) : (
        !models.length && <p>{query ? '没有匹配的模型。' : '还没有可用的模型。请先下载或导入本地权重。'}</p>
      )}
      {error && <p role="alert">{error}</p>}
      <div className="li-source-actions">
        <button className="fh-text" onClick={download}>
          <Download />
          浏览模型库
        </button>
        <button className="fh-text" onClick={local}>
          <FolderOpen />
          导入本地模型
        </button>
        <button className="fh-text" onClick={share}>
          <FileDown />
          导入配置码
        </button>
        <button className="fh-text" onClick={community}>
          <Library />
          社区配置
        </button>
      </div>
    </div>
  )
}
