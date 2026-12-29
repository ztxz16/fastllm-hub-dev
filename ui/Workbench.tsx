import { useEffect, useRef, useState } from 'react'
import { isTauri, invoke } from '@tauri-apps/api/core'
import {
  AlertCircle,
  Check,
  Clapperboard,
  Download,
  ImagePlus,
  Image as ImageIcon,
  Orbit,
  LoaderCircle,
  Play,
  Plus,
  RefreshCw,
  RotateCcw,
  Settings2,
  Shuffle,
  Square,
  Trash2,
  WandSparkles,
  X,
} from 'lucide-react'
import { call, pollVisible, type MediaModel, type StudioState, type Work, type ActiveWorld } from './api'
import './workbench.css'

const sections = [
  { id: 'video', title: '视频', Icon: Clapperboard, hint: 'Pika-H3-Flex、MiniMax-H3 或 MAGI-2 NVFP4' },
  { id: 'image', title: '图片', Icon: ImageIcon, hint: 'Qwen-Image-2.1 或 MiniMax-H3-Image' },
  { id: 'world', title: '世界模型', Icon: Orbit, hint: 'HY-NOMAS' },
] as const
const worldActions = [
  ['forward', '前进'],
  ['backward', '后退'],
  ['left', '左移'],
  ['right', '右移'],
  ['look_left', '左转'],
  ['look_right', '右转'],
  ['look_up', '抬头'],
  ['look_down', '低头'],
  ['stay', '停留'],
  ['follow_prompt', '跟随提示词'],
]
const pictureSamples = [
  ['产品摄影', '米白色的陶瓷咖啡杯摆在胡桃木桌面，窗边侧光，柔和阴影，极简产品摄影。'],
  ['插画', '一只小橘猫趴在窗台上，窗外是开满樱花的街道，水彩插画，细腻纸张纹理。'],
  ['海报', '一张复古户外旅行海报，远处是蓝色雪山，近处有橙色帐篷。顶部标题写着「去山里」。'],
]
const worldSamples = [
  ['山间小径', '第一人称视角，林间小径向前延伸，晨光穿过薄雾，右侧是一条清澈的小溪。'],
  ['太空站', '第一人称视角，银白色空间站内的宽阔走廊，左边的舷窗外是蓝色星球。'],
  ['古城', '站在江南古镇青石板路的中央，远处有一座石拱桥，两侧的灯笼随风摇曳。'],
]
const formats = (values: string[]) =>
  values.map((v) => {
    const [w, h] = v.split('x').map(Number)
    return [v, w > h ? '横屏' : w < h ? '竖屏' : '方形']
  })
const magiSizes = formats(['512x288', '288x512', '896x512', '512x896', '640x640', '1280x720', '720x1280'])
const imageSizes = formats([
  '1024x1024',
  '1344x768',
  '768x1344',
  '1152x896',
  '896x1152',
  '1536x1024',
  '1024x1536',
  '2048x2048',
  '512x512',
])
const worldSizes = formats(['384x224', '224x384', '256x160', '512x288', '768x448'])
const sizes = [
  ['832x480', '横屏'],
  ['480x832', '竖屏'],
  ['640x640', '方形'],
  ['768x448', '横屏'],
  ['448x768', '竖屏'],
  ['960x544', '横屏'],
  ['544x960', '竖屏'],
  ['1280x704', '横屏'],
  ['704x1280', '竖屏'],
  ['1344x768', '横屏'],
  ['768x1344', '竖屏'],
]
const durations = Array.from({ length: 14 }, (_, i) => 124 + 17 * i)
const stages: Record<string, string> = {
  queued: '等待生成',
  text: '编码提示词',
  vision: '读取画面',
  prepare: '准备模型',
  decode: '解码画面',
  denoise: '生成画面',
  video: '解码视频',
  audio: '合成声音',
  encoding: '编码提示词',
  encoding_image: '读取图片',
  denoising: '生成画面',
  decoding: '解码图片',
  audio_decode: '合成声音',
  video_decode: '解码视频',
  saving: '保存作品',
  encode: '编码视频',
  mux: '封装视频',
}
const samples = [
  [
    '城市夜景',
    '雨夜的上海，一辆青绿色有轨电车缓缓驶过，街灯在积水中映出金色倒影。镜头沿车身平稳跟拍，雨声中传来一声清脆的铃响。',
  ],
  [
    '自然风光',
    '清晨的湖泊被薄雾环绕，一只白鹭从水面起飞。镜头贴着水面向前推进，阳光穿过远处的松林，伴随风声和鸟鸣。',
  ],
  [
    '微距特写',
    '一滴水珠沿着苔藓的叶尖慢慢滑落，落入下方的小水洼，泛起细小的涟漪。微距镜头，柔和逆光，背景虚化，清晰的水滴声。',
  ],
]
const active = (c: Work) => ['queued', 'in_progress', 'cancelling'].includes(c.status)
const seconds = (n: number, fps = 24) => (n / fps).toFixed(2) + ' 秒'
const message = (e: unknown) => String(e).replace(/^Error: /, '')
function phase(c: Work) {
  switch (c.status) {
    case 'completed':
      return '已完成'
    case 'failed':
      return '生成失败'
    case 'cancelled':
      return '已取消'
    case 'cancelling':
      return '正在取消'
    case 'queued':
      return '排队中'
    default:
      return stages[c.stage] ?? (c.stage.startsWith('condition_') ? '处理参考图' : '生成中')
  }
}

type Frame = { blob: Blob; base64: string }
async function frame(file: File, png: boolean): Promise<Frame> {
  if (!['image/png', 'image/jpeg', 'image/webp'].includes(file.type) || file.size > 20 * 1024 ** 2)
    throw Error('请选择 20 MiB 以内的 JPG、PNG 或 WebP 图片。')
  const bitmap = await createImageBitmap(file)
  const canvas = document.createElement('canvas')
  const scale = Math.min(1, (png ? 960 : 1920) / Math.max(bitmap.width, bitmap.height))
  canvas.width = Math.max(1, Math.round(bitmap.width * scale))
  canvas.height = Math.max(1, Math.round(bitmap.height * scale))
  try {
    const ctx = canvas.getContext('2d')!
    ctx.fillStyle = '#fff'
    ctx.fillRect(0, 0, canvas.width, canvas.height)
    ctx.drawImage(bitmap, 0, 0, canvas.width, canvas.height)
  } finally {
    bitmap.close()
  }
  const blob = await new Promise<Blob>((resolve, reject) =>
    canvas.toBlob(
      (b) => (b ? resolve(b) : reject(Error('无法转换图片。'))),
      png ? 'image/png' : 'image/jpeg',
      0.91,
    ),
  )
  if (blob.size > 3 * 1024 ** 2) throw Error('图片过大，请缩小后再试。')
  const base64 = await new Promise<string>((resolve, reject) => {
    const reader = new FileReader()
    reader.onload = () => resolve(String(reader.result).split(',')[1])
    reader.onerror = () => reject(Error('无法读取图片。'))
    reader.readAsDataURL(blob)
  })
  return { blob, base64 }
}

function useObjectUrl(blob?: Blob) {
  const [url, set] = useState('')
  useEffect(() => {
    if (!blob) {
      set('')
      return
    }
    const src = URL.createObjectURL(blob)
    set(src)
    return () => URL.revokeObjectURL(src)
  }, [blob])
  return blob ? url : ''
}

function FrameInput({
  label,
  value,
  change,
  fail,
  busy,
  png = false,
}: {
  label: string
  png?: boolean
  value?: Frame
  change: (v?: Frame) => void
  fail: (s: string) => void
  busy: (v: boolean) => void
}) {
  const input = useRef<HTMLInputElement>(null)
  const url = useObjectUrl(value?.blob)
  const [loading, setLoading] = useState(false)
  return (
    <div className="vs-frame">
      <input
        hidden
        ref={input}
        type="file"
        accept="image/png,image/jpeg,image/webp"
        onChange={async (e) => {
          const f = e.target.files?.[0]
          e.target.value = ''
          if (!f) return
          busy(true)
          setLoading(true)
          fail('')
          try {
            change(await frame(f, png))
          } catch (e) {
            fail(message(e))
          } finally {
            busy(false)
            setLoading(false)
          }
        }}
      />
      <button className="vs-pick" disabled={loading} onClick={() => input.current?.click()}>
        {url ? <img alt="" src={url} /> : loading ? <LoaderCircle className="fh-spin" /> : <ImagePlus />}
        <span>{label}</span>
      </button>
      {value && (
        <button className="fh-icon" aria-label={'移除' + label} onClick={() => change()}>
          <X />
        </button>
      )}
    </div>
  )
}

function Player({ clip }: { clip: Work }) {
  const [blob, set] = useState<Blob>()
  const [problem, fail] = useState('')
  const [notice, note] = useState('')
  const [retry, reload] = useState(0)
  const [percent, progress] = useState(0)
  const src = useObjectUrl(blob)
  const picture = clip.group === 'image'
  const format = picture ? 'PNG' : 'MP4'
  const id = clip.id
  useEffect(() => {
    const abort = new AbortController()
    async function load() {
      const parts: Uint8Array<ArrayBuffer>[] = []
      let offset = 0,
        total = 0
      do {
        const part = await call('workbench.read', { id, offset }, abort.signal)
        abort.signal.throwIfAborted()
        const raw = atob(part.data)
        if (
          !raw.length ||
          part.size > 128 * 1024 ** 2 ||
          (total && total !== part.size) ||
          offset + raw.length > part.size
        )
          throw Error('作品文件不完整。')
        total = part.size
        const bytes = new Uint8Array(raw.length)
        for (let i = 0; i < bytes.length; i++) bytes[i] = raw.charCodeAt(i)
        parts.push(bytes)
        offset += bytes.length
        progress(Math.round((offset * 100) / total))
      } while (offset < total)
      set(new Blob(parts, { type: picture ? 'image/png' : 'video/mp4' }))
    }
    load().catch((e) => {
      if (!abort.signal.aborted) fail(message(e))
    })
    return () => abort.abort()
  }, [id, retry, picture])
  async function download() {
    if (isTauri()) {
      try {
        note('已保存到下载目录 · ' + (await invoke<string>('save_work', { id })))
      } catch (e) {
        note(message(e))
      }
    } else {
      const a = document.createElement('a')
      a.href = src
      a.download = 'FastLLM-' + id + '.' + format.toLowerCase()
      a.click()
    }
  }
  return (
    <>
      <div className="vs-screen">
        {src ? (
          picture ? (
            <img alt={clip.prompt} src={src} />
          ) : (
            <video
              src={src}
              controls
              playsInline
              preload="auto"
              aria-label="视频预览"
              onError={() => note('当前设备无法播放，请下载 MP4 后查看。')}
            />
          )
        ) : problem ? (
          <>
            <span>{problem}</span>
            <button
              className="fh-btn"
              onClick={() => {
                fail('')
                reload(retry + 1)
              }}
            >
              <RefreshCw />
              重试
            </button>
          </>
        ) : (
          <>
            <LoaderCircle className="fh-spin" />
            正在读取作品 · {percent}%
          </>
        )}
      </div>
      <div className="vs-deliver">
        <span>
          {notice ||
            (picture ? 'PNG · ' : 'MP4 · ' + (clip.fps ?? 24) + ' FPS · ') +
              (clip.elapsed / 1000).toFixed(1) +
              ' 秒生成'}
        </span>
        <button className="fh-btn primary" disabled={!src && !isTauri()} onClick={download}>
          <Download />
          下载 {format}
        </button>
      </div>
    </>
  )
}
function WorldControl({
  scene,
  busy,
  move,
  release,
}: {
  scene: ActiveWorld
  busy: boolean
  move: (a: string) => void
  release: () => void
}) {
  const [confirm, ask] = useState(false)
  return (
    <div className="vs-field vs-world">
      <div className="vs-line">
        <strong>当前世界</strong>
        <span className="vs-state ready">已连接</span>
      </div>
      <p>{scene.prompt}</p>
      {scene.can_move ? (
        <>
          <label>移动与视角</label>
          <div className="vs-directions">
            {worldActions.map(([a, label]) => (
              <button
                key={a}
                className="fh-btn"
                disabled={busy}
                onClick={() => {
                  ask(false)
                  move(a)
                }}
              >
                {label}
              </button>
            ))}
          </div>
          <small>每次操作会沿当前场景生成下一段。空闲约 10 分钟后，模型会释放场景。</small>
        </>
      ) : (
        <small>此启动项仅可创建世界。启用移动视角后可连续探索。</small>
      )}
      {confirm ? (
        <div className="vs-confirm">
          <span>结束后将保留片段，无法继续移动。</span>
          <button className="fh-action" onClick={() => ask(false)}>
            返回
          </button>
          <button className="fh-action danger" disabled={busy} onClick={release}>
            确认结束
          </button>
        </div>
      ) : (
        <button className="fh-btn" disabled={busy} onClick={() => ask(true)}>
          结束世界
        </button>
      )}
    </div>
  )
}
type Props = {
  info: StudioState
  section: MediaModel['group']
  switchTo: (group: MediaModel['group']) => void
  preferred: string
  select: (id: string) => void
  disabled: boolean
  refresh: (s: StudioState) => void
  add: () => void
  configure: (model: MediaModel) => void
  library: () => void
}

export default function Workbench(props: Props) {
  const [drafts, store] = useState({ image: '', video: '', world: '' })
  const [choices, remember] = useState<Partial<Record<MediaModel['group'], string>>>({})
  const { section, switchTo, library } = props
  return (
    <div className="vs">
      <div className="vs-top">
        <div className="vs-sections" role="group" aria-label="工作台">
          {sections.map(({ id, title, Icon }) => (
            <button key={id} aria-pressed={section === id} onClick={() => switchTo(id)}>
              <Icon />
              {title}
            </button>
          ))}
        </div>
        <button className="fh-btn" onClick={library}>
          <Settings2 />
          管理启动项
        </button>
      </div>
      <Workspace
        key={section}
        {...props}
        preferred={
          props.info.media?.models.some((m) => m.group === section && m.id === props.preferred)
            ? props.preferred
            : (choices[section] ?? '')
        }
        select={(id) => {
          remember((prev) => ({ ...prev, [section]: id }))
          props.select(id)
        }}
        prompt={drafts[section]}
        write={(text) => store((prev) => ({ ...prev, [section]: text }))}
      />
    </div>
  )
}

function Workspace({
  info,
  section,
  preferred,
  select,
  disabled,
  refresh,
  add,
  configure,
  prompt,
  write,
}: Props & { prompt: string; write: (s: string) => void }) {
  const { title, Icon, hint } = sections.find((x) => x.id === section)!
  const picture = section === 'image',
    world = section === 'world',
    video = section === 'video'
  const models = info.media?.models.filter((m) => m.group === section) ?? []
  const live = models.find((m) => m.status !== 'idle')
  const m = models.find((x) => x.id === preferred) ?? live ?? models[0]
  const ready = m?.status === 'ready'
  const loading = m?.status === 'loading'
  const blocked = live && live.id !== m?.id
  const animate =
    m &&
    (world ||
      (m.status === 'idle'
        ? !m.options.generate_only
        : m.capabilities.includes(picture ? 'image.edit' : 'video.animate')))
  const pika = m?.name === 'Pika-H3-Flex'
  const magi = m?.engine === 'fastmagi2'
  const fixed = pika || m?.engine === 'fasth3image'
  const [scene, setScene] = useState<ActiveWorld | null>(null)
  const currentWorld = world && ready && scene?.id === m.id ? scene : null
  const [all, update] = useState<Work[]>([])
  const clips = all.filter((c) => c.group === section)
  const [focus, show] = useState('')
  const [revision, bump] = useState(0)
  const [size, resize] = useState('')
  const [frames, duration] = useState(124)
  const [fps, rate] = useState(12.5)
  const [length, timing] = useState(5)
  const [steps, sample] = useState<string>()
  const [seed, random] = useState('')
  const [images, setImages] = useState(false)
  const [first, start] = useState<Frame>()
  const [last, end] = useState<Frame>()
  const [uploads, uploading] = useState(0)
  const [pending, lock] = useState(false)
  const [confirm, ask] = useState('')
  const [error, fail] = useState('')
  const [syncError, warn] = useState('')
  const [notice, note] = useState('')
  const selected = clips.find((c) => c.id === focus) ?? clips[0]
  const queue = all.filter(active)
  const working = queue.some((c) => c.entry === m?.id)
  const choices = picture ? imageSizes : world ? worldSizes : magi ? magiSizes : sizes
  const resolution = choices.some(([v]) => v === size)
    ? size
    : picture
      ? '1024x1024'
      : world
        ? '384x224'
        : magi
          ? '896x512'
          : pika
            ? '832x480'
            : '768x448'
  const [width, height] = resolution.split('x').map(Number)
  const withFrames = images && !!animate
  const tail = video && !magi
  const min = magi || world ? 1 : 2,
    max = world ? 32 : 100
  const stepValue = fixed ? '6' : (steps ?? (magi ? '16' : picture ? '40' : world ? '8' : '50'))
  const count = Number(stepValue)
  const wait = (busy: boolean) => uploading((n) => n + (busy ? 1 : -1))
  const outputFrames = magi
    ? 1 + Number(fps === 25) + 4 * Math.ceil((length * fps - 1 - Number(fps === 25)) / 4 - 1e-9)
    : frames
  const validation =
    magi && (1 + Math.floor((outputFrames - 1) / 4)) * (width / 16) * (height / 16) > 240000
      ? '请缩短时长或降低分辨率。'
      : !Number.isInteger(count) || count < min || count > max
        ? '请填写 ' + min + ' 至 ' + max + ' 的整数步数。'
        : seed !== '' && (!/^\d+$/.test(seed) || Number(seed) > 2147483647)
          ? '请输入 0 至 2147483647 的整数种子，留空为随机。'
          : ''
  const invalid = !prompt.trim() || (withFrames && !first && !(tail && last)) || uploads > 0 || !!validation
  const mediaName = world ? '世界' : title
  const textLabel = picture ? '文生图' : world ? '文字创建' : '文生视频'
  const imageLabel = picture ? '编辑图片' : world ? '图片创建' : '图生视频'
  const submit = picture ? (withFrames ? '编辑图片' : '生成图片') : world ? '创建世界' : '生成视频'
  const board = useRef<HTMLDivElement>(null)
  const form = useRef<HTMLDivElement>(null)
  useEffect(
    () =>
      pollVisible(
        (signal) => call('workbench.list', null, signal),
        ({ items, world }) => {
          setScene(world)
          update(items)
          warn('')
          return items.some(active) ? 1100 : 12000
        },
        (e) => warn(message(e)),
      ),
    [revision],
  )
  async function action(run: () => Promise<void>) {
    if (pending) return
    lock(true)
    fail('')
    note('')
    ask('')
    try {
      await run()
    } catch (e) {
      fail(message(e))
    } finally {
      lock(false)
      bump((v) => v + 1)
    }
  }
  function submitted(clip: Work) {
    update((list) => [clip, ...list.filter((x) => x.id !== clip.id)])
    show(clip.id)
    if (board.current && board.current.getBoundingClientRect().top > window.innerHeight * 0.75)
      board.current.scrollIntoView({ block: 'start', behavior: 'smooth' })
  }
  function generate() {
    if (!m || !ready || invalid) return
    void action(async () => {
      submitted(
        await call('workbench.generate', {
          id: m.id,
          prompt: prompt.trim(),
          width,
          height,
          ...(magi ? { seconds: length, fps } : video ? { frames } : {}),
          steps: count,
          seed: seed === '' ? undefined : Number(seed),
          first: withFrames ? first?.base64 : undefined,
          last: withFrames && tail ? last?.base64 : undefined,
        }),
      )
    })
  }
  function reuse(clip: Work) {
    const target = models.find((x) => x.id === clip.entry) ?? models.find((x) => x.name === clip.model)
    if (target) select(target.id)
    write(clip.prompt)
    resize(clip.width + 'x' + clip.height)
    if (clip.seconds) timing(clip.seconds)
    if (clip.fps) rate(clip.fps)
    if (durations.includes(clip.frames)) duration(clip.frames)
    sample(target?.name === clip.model ? String(clip.steps) : undefined)
    random(String(clip.seed))
    setImages(clip.first || clip.last)
    start(undefined)
    end(undefined)
    ask('')
    fail('')
    note(
      [!target && '原启动项不可用，请确认当前模型。', (clip.first || clip.last) && '请重新选择原始图片。']
        .filter(Boolean)
        .join(' '),
    )
    form.current?.scrollIntoView({ block: 'nearest', behavior: 'smooth' })
  }
  const stalled = !!(disabled || pending)
  return (
    <>
      <div className="vs-layout">
        <div className="vs-panel vs-form" ref={form}>
          <div className="vs-field">
            <div className="vs-line">
              <label htmlFor="vs-model">{world ? '世界模型' : title + '模型'}</label>
              {m && (
                <span className={'vs-state' + (ready ? ' ready' : '')}>
                  {ready ? '已就绪' : loading ? '启动中' : m.status === 'stopping' ? '停止中' : '未启动'}
                </span>
              )}
            </div>
            {m ? (
              <div className="vs-model">
                <select
                  id="vs-model"
                  value={m.id}
                  disabled={pending || !!uploads}
                  onChange={(e) => {
                    select(e.target.value)
                    sample(undefined)
                    resize('')
                    end(undefined)
                    fail('')
                    note('')
                  }}
                >
                  {models.map((x) => (
                    <option key={x.id} value={x.id}>
                      {x.title}
                      {x.name === x.title ? '' : ' · ' + x.name}
                    </option>
                  ))}
                </select>
                <button
                  className="fh-icon"
                  aria-label="编辑启动项"
                  title="编辑启动项"
                  onClick={() => configure(m)}
                  disabled={stalled}
                >
                  <Settings2 />
                </button>
                {m.status !== 'idle' && (
                  <button
                    className="fh-action"
                    disabled={stalled || working || m.status === 'stopping'}
                    title={working ? '请等待当前任务完成或先取消任务' : undefined}
                    onClick={() => action(async () => refresh(await call('media.stop', { id: m.id })))}
                  >
                    <Square />
                    {loading ? '取消' : '停止'}
                  </button>
                )}
              </div>
            ) : (
              <button className="fh-btn" onClick={add}>
                <Plus />
                添加{mediaName}启动项
              </button>
            )}
            {m?.error && <div className="vs-error">{m.error}</div>}
            {m?.pending_changes && <small>启动参数有更改，重启模型后生效。</small>}
            {blocked && <small>请先停止正在运行的「{live.title}」，再切换模型。</small>}
            {m && !m.supported && <small>请在模型库安装匹配的引擎。</small>}
            {!m && <small>请在模型库添加 {hint}。</small>}
          </div>
          {currentWorld ? (
            <WorldControl
              scene={currentWorld}
              busy={stalled || working}
              move={(a) =>
                action(async () =>
                  submitted(
                    await call('workbench.move', {
                      id: currentWorld.id,
                      cursor: currentWorld.cursor,
                      action: a,
                    }),
                  ),
                )
              }
              release={() =>
                action(async () => {
                  await call('workbench.release', { id: currentWorld.id, cursor: currentWorld.cursor })
                  setScene(null)
                })
              }
            />
          ) : (
            <>
              <div className="vs-tabs" role="group" aria-label="创作方式">
                <button aria-pressed={!withFrames} disabled={!!uploads} onClick={() => setImages(false)}>
                  {textLabel}
                </button>
                <button
                  aria-pressed={withFrames}
                  disabled={!animate || !!uploads}
                  onClick={() => setImages(true)}
                >
                  {imageLabel}
                </button>
              </div>
              {m && !animate && <small>在启动配置中启用图片输入并重启模型后，可使用{imageLabel}。</small>}
              {withFrames && (
                <div className="vs-field">
                  <div className={tail ? 'vs-pair' : ''}>
                    <FrameInput
                      label={picture ? '原图' : world ? '初始场景' : '首帧'}
                      png={!video}
                      value={first}
                      change={start}
                      fail={fail}
                      busy={wait}
                    />
                    {tail && <FrameInput label="尾帧" value={last} change={end} fail={fail} busy={wait} />}
                  </div>
                  <small>
                    {tail ? '首尾帧至少选择一张。' : magi ? '此模型支持一张首帧。' : ''}支持 JPG、PNG 和
                    WebP。
                  </small>
                </div>
              )}
              <div className="vs-field">
                <div className="vs-line">
                  <label htmlFor="vs-prompt">提示词</label>
                  <small>{prompt.length} / 2000</small>
                </div>
                <textarea
                  id="vs-prompt"
                  rows={5}
                  value={prompt}
                  maxLength={2000}
                  placeholder={
                    picture
                      ? withFrames
                        ? '描述希望对原图做的修改…'
                        : '描述主体、光线、画面风格和构图…'
                      : world
                        ? '描述你想探索的环境、光线和起始视角…'
                        : '描述场景、主体动作、镜头和声音…'
                  }
                  onChange={(e) => write(e.target.value)}
                />
                <div className="vs-examples">
                  {(picture ? pictureSamples : world ? worldSamples : samples).map(([label, text]) => (
                    <button key={label} title={text} onClick={() => write(text)}>
                      {label}
                    </button>
                  ))}
                </div>
              </div>
              <div className={video ? 'vs-pair' : 'vs-field'}>
                <label className="vs-field">
                  画幅
                  <select value={resolution} onChange={(e) => resize(e.target.value)}>
                    {choices.map(([v, label]) => (
                      <option key={v} value={v}>
                        {label} · {v.replace('x', ' × ')}
                      </option>
                    ))}
                  </select>
                </label>
                {magi ? (
                  <label className="vs-field">
                    时长
                    <select value={length} onChange={(e) => timing(Number(e.target.value))}>
                      {[1.6, 3, 5, 8, 10, 15].map((n) => (
                        <option key={n} value={n}>
                          {n} 秒
                        </option>
                      ))}
                    </select>
                  </label>
                ) : (
                  video && (
                    <label className="vs-field">
                      时长
                      <select value={frames} onChange={(e) => duration(Number(e.target.value))}>
                        {durations.map((n) => (
                          <option key={n} value={n}>
                            {seconds(n)} · {n} 帧
                          </option>
                        ))}
                      </select>
                    </label>
                  )
                )}
              </div>
              {magi && (
                <small>
                  按帧对齐后约 {seconds(outputFrames, fps)} · {outputFrames} 帧 · {fps} FPS
                </small>
              )}
              <details className="vs-advanced">
                <summary>
                  更多参数{' '}
                  <small>
                    {count} 步 · {seed ? '种子 ' + seed : '随机种子'}
                  </small>
                </summary>
                {magi && (
                  <label className="vs-field">
                    帧率
                    <select value={fps} onChange={(e) => rate(Number(e.target.value))}>
                      <option value="12.5">12.5 FPS</option>
                      <option value="25">25 FPS</option>
                    </select>
                  </label>
                )}
                <div className="vs-pair">
                  <label className="vs-field">
                    采样步数
                    <input
                      type="number"
                      min={min}
                      max={max}
                      step="1"
                      value={stepValue}
                      disabled={fixed}
                      onChange={(e) => sample(e.target.value)}
                    />
                  </label>
                  <div className="vs-field">
                    <label htmlFor="vs-seed">种子</label>
                    <div className="vs-seed">
                      <input
                        id="vs-seed"
                        inputMode="numeric"
                        placeholder="随机"
                        value={seed}
                        maxLength={10}
                        onChange={(e) => random(e.target.value)}
                      />
                      <button
                        title="恢复随机种子"
                        className="fh-icon"
                        aria-label="恢复随机种子"
                        onClick={() => random('')}
                      >
                        <Shuffle />
                      </button>
                    </div>
                  </div>
                </div>
                <small>
                  {fixed ? '该模型固定为 6 步。' : '采样步数 ' + min + ' 至 ' + max + '。'}种子范围为 0 至
                  2147483647。
                </small>
              </details>
              {validation && (
                <div className="vs-error" role="alert">
                  {validation}
                </div>
              )}
              {notice && <span className="vs-hint">{notice}</span>}
              {!ready && m ? (
                <button
                  className="fh-btn primary vs-submit"
                  disabled={stalled || m.status !== 'idle' || blocked || !m.supported}
                  onClick={() => action(async () => refresh(await call('media.start', { id: m.id })))}
                >
                  {loading ? <LoaderCircle className="fh-spin" /> : <Play />}
                  {loading ? '正在启动模型' : '启动' + mediaName + '模型'}
                </button>
              ) : (
                <button
                  className="fh-btn primary vs-submit"
                  disabled={stalled || !m || invalid || queue.length >= 4 || (world && working)}
                  onClick={generate}
                >
                  <WandSparkles />
                  {queue.length >= 4
                    ? '队列已满'
                    : world && working
                      ? '正在创建世界'
                      : working
                        ? '加入队列'
                        : submit}
                </button>
              )}
              {ready && !working && <small>首次生成需要加载权重，可以离开此页等待。</small>}
            </>
          )}
          {error && (
            <div role="alert" className="vs-error">
              {error}
            </div>
          )}
        </div>
        <div className="vs-board" ref={board}>
          <section className="vs-panel vs-preview">
            <div className="vs-line">
              <h2>{world ? '场景' : title}预览</h2>
              <small>
                {selected
                  ? selected.model
                  : picture
                    ? 'PNG'
                    : world
                      ? '24 FPS · 无声'
                      : magi
                        ? fps + ' FPS · MP4'
                        : '24 FPS · MP4'}
              </small>
            </div>
            {selected?.status === 'completed' ? (
              <Player key={selected.id} clip={selected} />
            ) : (
              <div className="vs-screen">
                {!selected ? (
                  <>
                    <div className="vs-emblem">
                      <Icon />
                    </div>
                    <strong>
                      {picture ? '生成的图片' : world ? '探索的场景' : '生成的视频'}会显示在这里
                    </strong>
                    <span>
                      {m
                        ? resolution.replace('x', ' × ') +
                          (video ? ' · ' + seconds(outputFrames, magi ? fps : 24) : '')
                        : '先添加一个' + mediaName + '启动项'}
                    </span>
                  </>
                ) : active(selected) ? (
                  <>
                    <LoaderCircle className="fh-spin" />
                    <strong>
                      {phase(selected)} · {selected.progress}%
                    </strong>
                    <progress max={100} value={selected.progress} aria-label="生成进度" />
                    <span>
                      {selected.total > 0 ? selected.current + ' / ' + selected.total + ' · ' : ''}已用时{' '}
                      {Math.floor(selected.elapsed / 1000)} 秒
                    </span>
                    {selected.status === 'in_progress' && ['text', 'prepare'].includes(selected.stage) && (
                      <span>此阶段可能需要从磁盘加载权重，任务会在后台继续。</span>
                    )}
                    <button
                      className="vs-cancel"
                      disabled={pending || selected.status === 'cancelling'}
                      onClick={() =>
                        action(async () => {
                          const next = await call('workbench.cancel', { id: selected.id })
                          update((rows) => rows.map((r) => (r.id === next.id ? next : r)))
                        })
                      }
                    >
                      <Square />
                      取消生成
                    </button>
                  </>
                ) : (
                  <>
                    {selected.error ? <AlertCircle /> : <Icon />}
                    <strong>{phase(selected)}</strong>
                    <span>{selected.error || '可以复用参数重新生成'}</span>
                  </>
                )}
              </div>
            )}
            {selected && (
              <div className="vs-description">
                <p>{selected.prompt}</p>
                <small>
                  {selected.width} × {selected.height}{' '}
                  {!picture && ' · ' + seconds(selected.frames, selected.fps)} · {selected.steps} 步 · 种子{' '}
                  {selected.seed}
                  {(selected.first || selected.last) && ' · ' + imageLabel}
                  {selected.action && ' · ' + worldActions.find(([a]) => a === selected.action)?.[1]}
                </small>
                {confirm === selected.id ? (
                  <div className="vs-confirm">
                    <span>{selected.status === 'completed' ? '永久删除作品和记录？' : '删除这条记录？'}</span>
                    <button className="fh-action" onClick={() => ask('')}>
                      取消
                    </button>
                    <button
                      className="fh-action danger"
                      disabled={pending}
                      onClick={() =>
                        action(async () => {
                          await call('workbench.remove', { id: selected.id })
                          update((list) => list.filter((x) => x.id !== selected.id))
                          show('')
                        })
                      }
                    >
                      <Trash2 />
                      确认删除
                    </button>
                  </div>
                ) : (
                  <div className="vs-inline">
                    <button
                      className="fh-action"
                      disabled={!!uploads || pending || !!currentWorld}
                      onClick={() => reuse(selected)}
                    >
                      <RotateCcw />
                      复用参数
                    </button>
                    {!active(selected) && selected.id !== currentWorld?.cursor && (
                      <button
                        className="fh-action danger"
                        disabled={pending}
                        onClick={() => ask(selected.id)}
                      >
                        <Trash2 />
                        删除
                      </button>
                    )}
                  </div>
                )}
              </div>
            )}
          </section>
          <section className="vs-panel vs-gallery">
            <div className="vs-line">
              <h2>生成记录 {clips.length > 0 && <span>{clips.length}</span>}</h2>
              <small>{queue.length ? queue.length + ' 个任务进行中' : '作品保存在 Hub 所在设备'}</small>
            </div>
            {syncError && (
              <div role="alert" className="vs-error">
                {syncError}
              </div>
            )}
            {clips.length ? (
              <div className="vs-list">
                {clips.map((c) => (
                  <button
                    key={c.id}
                    aria-pressed={c.id === selected?.id}
                    onClick={() => {
                      show(c.id)
                      ask('')
                      board.current?.scrollIntoView({ block: 'nearest' })
                    }}
                  >
                    <span className="vs-tile">
                      {active(c) ? (
                        <LoaderCircle className="fh-spin" />
                      ) : c.status === 'completed' ? (
                        <Icon />
                      ) : (
                        <AlertCircle />
                      )}
                    </span>
                    <span className="vs-caption">
                      <b>{c.prompt}</b>
                      <small>
                        {new Date(c.created).toLocaleString('zh-CN', {
                          month: 'numeric',
                          day: 'numeric',
                          hour: '2-digit',
                          minute: '2-digit',
                        })}{' '}
                        · {c.width} × {c.height} {!picture && ' · ' + seconds(c.frames, c.fps)}
                        {c.action && ' · ' + worldActions.find(([a]) => a === c.action)?.[1]}
                      </small>
                    </span>
                    <span className="vs-label">
                      {active(c) ? c.progress + '%' : phase(c)}
                      {c.id === selected?.id && <Check />}
                    </span>
                  </button>
                ))}
              </div>
            ) : (
              <p>暂无生成记录</p>
            )}
          </section>
        </div>
      </div>
    </>
  )
}
