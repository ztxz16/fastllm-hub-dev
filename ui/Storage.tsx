import { useEffect, useState } from 'react'
import { invoke, isTauri } from '@tauri-apps/api/core'
import { FolderOpen, FolderPlus, Check, FileBox, ChevronRight, ArrowLeft } from 'lucide-react'
import { call, type StudioState, type ModelSelection, type ModelImport, type MediaModel } from './api'
import { fmt } from './Downloads'

type Props = {
  info: StudioState
  refresh: (s: StudioState) => void
  importing: boolean
  openImported: (next: StudioState, id: string) => void
  openMedia: (model: MediaModel) => void
}
type Mode = 'library' | 'folder' | 'gguf'
type Place = { id: string; path: string; registered: boolean }
const message = (e: unknown) => String(e).replace(/^Error: /, '')
export default function Storage({ info, refresh, importing, openMedia, openImported }: Props) {
  const [error, fail] = useState('')
  const [busy, setBusy] = useState(false)
  const [mode, choose] = useState<Mode>()
  const [location, browse] = useState<ModelSelection>()
  const [roots, setRoots] = useState<Place[]>()
  const [contents, list] = useState<{ folders: string[]; files: string[] }>()
  const root = roots?.find((l) => l.id === location?.id)
  const current = info.locations?.find((l) => l.default)
  const [changed, setChanged] = useState(false)
  useEffect(() => {
    if (!mode) return
    const ac = new AbortController()
    async function read() {
      if (location) {
        const v = await call('storage.browse', location, ac.signal)
        if (!ac.signal.aborted) list(v)
      } else {
        const v = await call('storage.places', null, ac.signal)
        if (!ac.signal.aborted) setRoots(v.roots)
      }
    }
    read().catch((e) => {
      if (!ac.signal.aborted) fail(message(e))
    })
    return () => ac.abort()
  }, [mode, location])
  function navigate(to?: ModelSelection) {
    fail('')
    list(undefined)
    browse(to)
  }
  function back() {
    if (location)
      navigate(location.parts.length ? { ...location, parts: location.parts.slice(0, -1) } : undefined)
    else {
      fail('')
      choose(undefined)
    }
  }
  async function select(kind: Mode, target?: ModelSelection, create = false) {
    fail('')
    setChanged(false)
    if (!target && !isTauri()) {
      setRoots(undefined)
      choose(kind)
      return
    }
    setBusy(true)
    try {
      let path: string | null = null
      if (!target) {
        path = await invoke<string | null>('choose_model_path', { gguf: kind === 'gguf' })
        if (!path) return
      }
      if (kind === 'library') {
        const next = target
          ? target.id === 'default'
            ? await call('storage.default', { id: 'default' })
            : await call('storage.library', create ? { ...target, create: true } : target)
          : await invoke<StudioState>('model_folder', { path, importing: false })
        refresh(next)
        navigate()
        choose(undefined)
        setChanged(true)
        return
      }
      const result = target
        ? await call('storage.choose', target)
        : await invoke<ModelImport>('model_folder', { path, importing: true })
      if ('media' in result) openMedia(result.media)
      else {
        refresh(result.state)
        openImported(result.state, result.id)
      }
    } catch (e) {
      fail(message(e))
    } finally {
      setBusy(false)
    }
  }
  const files = mode === 'gguf' ? contents?.files : undefined
  return (
    <div className="dl-locations dl-import">
      {!mode ? (
        importing ? (
          <>
            <div className="dl-pick-options">
              <button disabled={busy} onClick={() => select('folder')}>
                <FolderOpen />
                <strong>选择模型文件夹</strong>
              </button>
              <button disabled={busy} onClick={() => select('gguf')}>
                <FileBox />
                <strong>选择 GGUF 文件</strong>
              </button>
            </div>
            <small>{!isTauri() && '选择服务器上的模型。'}原文件保留在原处，不会复制。</small>
          </>
        ) : (
          <>
            <section>
              <div className="dl-line">
                <FolderOpen />
                <strong>{info.directory}</strong>
              </div>
              <small>
                {current?.online === false
                  ? '文件夹不可用'
                  : info.free_bytes != null
                    ? '可用空间 ' + fmt(info.free_bytes)
                    : '当前模型库'}
              </small>
            </section>
            <small>仅更改新下载的位置，已有模型留在原处。</small>
            <div className="dl-line">
              <button className="fh-btn primary" disabled={busy} onClick={() => select('library')}>
                更改文件夹
              </button>
              {current && current.id !== 'default' && (
                <button
                  className="fh-text"
                  disabled={busy}
                  onClick={() => select('library', { id: 'default', parts: [] })}
                >
                  恢复默认
                </button>
              )}
            </div>
            {changed && <small role="status">已更新模型库文件夹。</small>}
          </>
        )
      ) : (
        <>
          <div className="dl-current">
            <button className="fh-icon" aria-label="返回上一级" disabled={busy} onClick={back}>
              <ArrowLeft />
            </button>
            <strong>
              {root && location
                ? [root.path, ...location.parts].join(root.path.includes('\\') ? '\\' : '/')
                : '服务器文件夹'}
            </strong>
          </div>
          <div className="dl-entries" key={JSON.stringify(location)}>
            {!location
              ? roots?.map((r) => (
                  <button key={r.id} disabled={busy} onClick={() => navigate({ id: r.id, parts: [] })}>
                    <FolderOpen />
                    <span>{r.path}</span>
                    <ChevronRight />
                  </button>
                ))
              : contents && (
                  <>
                    {contents.folders.map((name) => (
                      <button
                        key={name}
                        disabled={busy}
                        onClick={() => navigate({ ...location, parts: [...location.parts, name] })}
                      >
                        <FolderOpen />
                        <span>{name}</span>
                        <ChevronRight />
                      </button>
                    ))}
                    {files?.map((name) => (
                      <button
                        key={name}
                        disabled={busy}
                        onClick={() => select(mode, { ...location, parts: [...location.parts, name] })}
                      >
                        <FileBox />
                        <span>{name}</span>
                      </button>
                    ))}
                    {!contents.folders.length && !files?.length && (
                      <small>{mode === 'gguf' ? '此处没有 GGUF 文件' : '没有子文件夹'}</small>
                    )}
                  </>
                )}
          </div>
          {!error && (!roots || (location && !contents)) && <small>正在打开文件夹…</small>}
          {!roots?.length && roots && <small>没有可用的服务器文件夹。</small>}
          {location &&
            contents &&
            (mode === 'gguf' ? (
              <small>选择 GGUF 文件，分片模型只需选择其中一片。</small>
            ) : (
              <div className="dl-line">
                {(mode !== 'library' || root?.registered || location.parts.length > 0) && (
                  <button className="fh-btn primary" disabled={busy} onClick={() => select(mode, location)}>
                    <Check />
                    选择此文件夹
                  </button>
                )}
                {mode === 'library' && (
                  <button className="fh-btn" disabled={busy} onClick={() => select(mode, location, true)}>
                    <FolderPlus />
                    新建并使用 FastLLM-Models
                  </button>
                )}
              </div>
            ))}
        </>
      )}
      {busy && <small role="status">正在打开…</small>}
      {error && (
        <p className="fh-error" role="alert">
          {error}
        </p>
      )}
    </div>
  )
}
