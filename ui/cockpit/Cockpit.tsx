import { useState } from 'react'
import {
  Activity, Cpu, Flag, Gauge, MemoryStick, Radio, Thermometer, Timer, Zap,
} from 'lucide-react'
import type { Metrics, StudioState } from '../api'
import type { summarize } from '../metrics'
import { Fabric } from './Fabric'

const art = {
  gpu: new URL('./gpu.webp', import.meta.url).href,
  cpu: new URL('./cpu.webp', import.meta.url).href,
  ram: new URL('./ram.webp', import.meta.url).href,
}
type Totals = ReturnType<typeof summarize>
type Reading = number | null | undefined
const fmt = (v: Reading, digits = 0) => v == null || !Number.isFinite(v) ? '—' :
  v.toLocaleString('en-US', { minimumFractionDigits: digits, maximumFractionDigits: digits })
const gib = (mib: Reading) => fmt(mib == null ? null : mib / 1024, 1)
const pct = (v: Reading, total: Reading) => v != null && total ? 100 * v / total : null
const clock = (at: number) => new Date(at).toLocaleTimeString('zh-CN', { hour12: false })
const point = (angle: number, r: number) => {
  const a = angle * Math.PI / 180
  return [150 + r * Math.sin(a), 147 - r * Math.cos(a)]
}
const at = (angle: number, r: number) => point(angle, r).map(v => v.toFixed(2)).join(' ')
const arc = (r: number, a: number, b: number) =>
  'M' + at(a, r) + ' A' + r + ' ' + r + ' 0 ' + (b - a > 180 ? 1 : 0) + ' 1 ' + at(b, r)
const sweep = 246
const start = -sweep / 2
const mark = (t: number) => start + t * sweep
const ticks = Array.from({ length: 61 }, (_, i) => {
  const a = mark(i / 60)
  return <path key={i} d={'M' + at(a, 110) + ' L' + at(a, i % 10 ? i % 5 ? 105 : 102 : 97)}
    stroke={i >= 51 ? '#ff6038' : i % 5 ? '#69717d' : '#eff1f5'} strokeWidth={i % 5 ? 1 : 1.8} />
})
const segments = Array.from({ length: 60 }, (_, i) => arc(121, mark(i / 60) + .37, mark((i + 1) / 60) - .37))
const compact = (v: number) => v >= 1e6 ? +(v / 1e6).toFixed(1) + 'M' : v >= 1000 ? +(v / 1000).toFixed(1) + 'k' : String(v)

// Six labelled sectors. Keep both needles on a stable scale as new rounds arrive.
function fullScale(peak: number, fallback: number) {
  if (!peak) return fallback
  const unit = 10 ** Math.floor(Math.log10(peak / 6))
  return Math.max(6, 6 * unit * ([1, 1.5, 2, 2.5, 3, 4, 5, 6, 8, 10].find(n => n * unit * 6 >= peak) ?? 10))
}

function Dial({ metric, value, peak, working }: {
  metric: 'Prefill' | 'Decode'; value: Reading; peak: number; working: boolean
}) {
  const decode = metric === 'Decode'
  const ceiling = fullScale(peak, decode ? 300 : 30000)
  const fraction = Math.max(0, Math.min(1, (value ?? 0) / ceiling))
  const angle = mark(fraction)
  const text = fmt(value, (value ?? 0) < (decode ? 1000 : 10) ? 1 : 0)
  const unit = value != null ? text + ' tok/s' : '暂无有效样本'
  return (
    <div className={'rpm ' + (decode ? 'rpm-decode' : 'rpm-prefill') + (working ? ' working' : '')}>
      <svg viewBox="0 0 300 252" role="img" aria-label={metric + ' ' + unit}>
        <defs>
          <radialGradient id={'face-' + metric} cx=".5" cy=".58" r=".61">
            <stop stopColor="#121419" /><stop offset=".68" stopColor="#191c22" />
            <stop offset="1" stopColor="#0b0d11" />
          </radialGradient>
          <linearGradient id={'bezel-' + metric} x1="0" y1="0" x2=".6" y2="1">
            <stop stopColor="#242930" /><stop offset=".35" stopColor="#818993" />
            <stop offset=".63" stopColor="#252930" /><stop offset="1" stopColor="#07080b" />
          </linearGradient>
          <linearGradient id={'tail-' + metric} x1="0" y1="0" x2="0" y2="1">
            <stop stopColor="#ff6a32" /><stop offset="1" stopColor="#ff3612" stopOpacity="0" />
          </linearGradient>
        </defs>
        <circle cx="150" cy="147" r="134" fill={'url(#face-' + metric + ')'} />
        <g fill="none">
          <path d={arc(137, -129, 129)} stroke={'url(#bezel-' + metric + ')'} strokeWidth="2" />
          <path d={arc(133, -127, 127)} stroke="#07080b" strokeWidth="3" />
          <path d={arc(130, -124, 124)} stroke="#3b414a" />
          <path d={arc(114, -123, 123)} stroke="#30363e" />
          <path d={arc(74, -116, 116)} stroke="#ffffff14" />
          <path d={arc(72, -123, 123)} strokeDasharray="1 3" stroke="#ffffff30" />
          <path d={arc(132, mark(.85), mark(1))} stroke="#ff4e1d" strokeWidth="2" />
          {ticks}
          {segments.map((d, i) => <path key={i} d={d} strokeWidth="10" className={i >= 51 ? 'rpm-redline' : 'rpm-off'} />)}
          <g>
            {segments.slice(0, Math.round(fraction * segments.length)).map((d, i) =>
              <path key={i} d={d} strokeWidth="10" className={i >= 51 ? 'rpm-hot' : 'rpm-lit'} />)}
          </g>
        </g>
        {Array.from({ length: 7 }, (_, i) => {
          const [x, y] = point(mark(i / 6), 86)
          return <text key={i} x={x} y={y + 4} fill={i === 6 ? '#ff6942' : '#aab2be'}
            className="rpm-tick">{compact(+(ceiling * i / 6).toFixed(2))}</text>
        })}
        <g className="rpm-hand" style={{ transform: 'rotate(' + angle + 'deg)' }}>
          <path d="M150 15 143 73 157 73Z" fill={'url(#tail-' + metric + ')'} />
          <path d="M150 14 146.3 49 153.7 49Z" fill="#ff5521" />
          <path d="M150 14 149.4 46 151.4 46Z" fill="#fff2bd" />
        </g>
        <text x="150" y="112" className="rpm-name">{metric.toUpperCase()}</text>
        <text x="149" y="162" className="rpm-speed" style={{ fontSize: text.length > 6 ? '30px' : text.length > 5 ? '38px' : '46px' }}>{text}</text>
        <text x="150" y="184" className="rpm-units">tok/s</text>
        <g transform="translate(133 207) skewX(-24)">
          {[0, 1, 2].map(i => <rect x={i * 11} y="0" width="8" height="9" key={i} opacity={.36 + .31 * i} />)}
        </g>
      </svg>
    </div>
  )
}

function Meter({ label, percent, value }: { label: string; percent: Reading; value: string }) {
  return <div className="pit-meter">
    <div><span>{label}</span><b>{value}</b></div>
    <div className="pit-track"><i style={{ width: Math.min(100, Math.max(0, percent ?? 0)) + '%' }} /></div>
  </div>
}

function DeviceArt({ kind, name }: { kind: keyof typeof art; name: string }) {
  return <div className={'pit-render ' + kind} title="设备示意图，外观不代表实际型号">
    <img src={art[kind]} alt="" draggable="false" />
    <div className="pit-model" title={name}>{name}</div>
  </div>
}
function HardwareGrid({ data, info, disconnected }: Pick<Props, 'data' | 'info' | 'disconnected'>) {
  const [selected, choose] = useState<string>()
  const [map, showMap] = useState(true)
  const hw = data?.hardware
  const delayed = !!data && !!hw && data.at - hw.at > 10000
  const sampling = disconnected ? '采样中断' : !hw ? '正在采集' :
    (delayed ? '上次采样' : '实时采样') + ' · ' + clock(hw.at)
  const gpus = hw?.gpus ?? []
  const assigned = info.engine.gpus?.split(',').map(id => id.trim())
  const gpu = gpus.find(g => g.index === selected) ?? gpus.find(g => assigned?.includes(g.index)) ?? gpus[0]
  const level = (n: Reading, u: string) => n == null ? '—' : fmt(n) + u
  const memory = (used: Reading, total: Reading) => used == null || !total ? '—' : gib(used) + ' / ' + gib(total) + ' GiB'
  const cpu = hw?.processor?.replace(/\(R\)|\(TM\)/gi, '').replace(/\s+/g, ' ') || '系统处理器'
  const name = gpu?.name.replace(/^NVIDIA /i, '') ?? (!hw ? '正在采集设备' : hw.gpu_available === false ? 'GPU 采集不可用' : '未发现可见显卡')
  const power = gpus.filter(g => g.power != null)
  const watts = power.length && power.length === gpus.length ? power.reduce((sum, g) => sum + g.power!, 0) : null
  return <div className="pit">
    <div className="pit-head">
      <h2><i />{map ? '硬件拓扑' : '硬件监控'}</h2>
      <div className="pit-switch" role="group" aria-label="硬件视图">
        <button aria-pressed={map} onClick={() => showMap(true)}>3D 拓扑</button>
        <button aria-pressed={!map} onClick={() => showMap(false)}>设备参数</button>
      </div>
      {!map && gpus.length > 1 && <div className="pit-picker" role="group" aria-label="选择显卡">
        {gpus.map(g => <button key={g.index} aria-pressed={gpu.index === g.index}
          onClick={() => choose(g.index)} title={g.name + ' · 显存 ' + memory(g.used, g.total)}>
          GPU {g.index} <b>{level(g.util, '%')}</b>
        </button>)}
      </div>}
      {!map && <span className={disconnected || delayed ? 'late' : ''}><Radio />{sampling}</span>}
    </div>
    {map ? <Fabric data={data} stale={disconnected || delayed} sampling={sampling} selected={gpu?.index} select={choose} /> : <div className="pit-grid">
      <article className="pit-card pit-gpu">
        <div className="pit-type"><h3><Gauge />GPU {gpu?.index}</h3><span>{gpu?.sm ? 'SM ' + gpu.sm : '显卡'}</span></div>
        <DeviceArt kind="gpu" name={name} />
        <div className="pit-aux">
          <span><Thermometer />{level(gpu?.temp, ' °C')}</span>
          <span title={[gpu?.limit && '功耗上限 ' + fmt(gpu.limit) + ' W', watts != null && '显卡总功耗 ' + fmt(watts) + ' W'].filter(Boolean).join(' · ')}><Zap />{level(gpu?.power, ' W')}</span>
          <span title={gpu?.fan != null ? '风扇 ' + fmt(gpu.fan) + '%' : undefined}><Activity />{level(gpu?.clock, ' MHz')}</span>
        </div>
        <Meter label="GPU 负载" percent={gpu?.util} value={level(gpu?.util, '%')} />
        <Meter label="显存" percent={pct(gpu?.used, gpu?.total)} value={memory(gpu?.used, gpu?.total)} />
      </article>
      <article className="pit-card">
        <div className="pit-type"><h3><Cpu />CPU</h3><span>处理器</span></div>
        <DeviceArt kind="cpu" name={cpu} />
        <div className="pit-aux"><span>可用线程</span><b>{fmt(hw?.threads)}</b></div>
        <Meter label="CPU 负载" percent={hw?.cpu} value={level(hw?.cpu, '%')} />
        <div className="pit-stat"><span>Hub 架构</span><b>{hw?.arch || '—'}</b></div>
      </article>
      <article className="pit-card">
        <div className="pit-type"><h3><MemoryStick />内存</h3><span>系统</span></div>
        <DeviceArt kind="ram" name={hw?.total ? gib(hw.total) + ' GiB 系统内存' : '系统内存'} />
        <div className="pit-aux"><span>已用 / 总量</span><b>{memory(hw?.used, hw?.total)}</b></div>
        <Meter label="内存占用" percent={pct(hw?.used, hw?.total)} value={level(pct(hw?.used, hw?.total), '%')} />
        <div className="pit-stat"><span>可用内存</span><b>{hw?.total && hw.used != null ? gib(hw.total - hw.used) + ' GiB' : '—'}</b></div>
      </article>
    </div>}
  </div>
}

type Props = { data?: Metrics; info: StudioState; totals: Totals; disconnected: boolean }

export function Cockpit({ data, info, totals, disconnected }: Props) {
  const [average, setAverage] = useState(false)
  const { rows, peak, input, cached } = totals
  const last = rows.at(-1)
  const read = average ? totals.prefill : last?.prefill
  const speed = average ? totals.decode : last?.decode
  const delay = average ? totals.ttft : last?.first
  const concurrency = info.engine.concurrency ?? info.engine.plan?.concurrency
  const model = last && (info.models.find(m => m.id === last.model)?.name || last.model)
  const phase = disconnected ? null : data?.phase
  const status = disconnected ? '连接中断' : phase === 'prefill' ? '预填充' : phase === 'decode' ? '生成中'
    : phase || data?.native?.requests.active ? '推理中' : info.engine.status === 'ready' ? '就绪'
    : info.engine.status === 'loading' ? '加载中' : info.engine.status === 'stopping' ? '停止中' : '待机'
  const fastest = (metric: 'prefill' | 'decode') => Math.max(0, ...rows.map(r => r[metric] ?? 0))
  return <>
    <HardwareGrid data={data} info={info} disconnected={disconnected} />
    <div className="race-console">
      <div className="race-strip">
        <div><Flag /> <span>INFERENCE</span> <em>GT</em></div>
        <div role="group" aria-label="速度统计">
          <button onClick={() => setAverage(false)} aria-pressed={!average}>最近一轮</button>
          <button onClick={() => setAverage(true)} aria-pressed={average}>区间平均</button>
        </div>
      </div>
      <div className="race-cluster">
        <Dial metric="Prefill" value={read} peak={fastest('prefill')} working={phase === 'prefill'} />
        <div className="race-center">
          <div className={'race-state' + (phase ? ' live' : '')}><i />{status}</div>
          <div className="race-badge"><Timer />首字延迟</div>
          {delay != null && delay >= 1000
            ? <strong>{fmt(delay / 1000, delay < 10000 ? 2 : 1)}<sub>s</sub></strong>
            : <strong>{fmt(delay, delay != null && delay < 10 ? 1 : 0)}<sub>ms</sub></strong>}
          <span>{!last ? '等待有效请求' : average ? rows.length + ' 次成功请求' : clock(last.at) + ' 完成'}</span>
          {last && !average && <span className="race-record" title={model}>{model}{last.prompt > 0 && last.cached === last.prompt ? ' · 全缓存命中' : ''}</span>}
        </div>
        <Dial metric="Decode" value={speed} peak={fastest('decode')} working={phase === 'decode'} />
      </div>
      <div className="race-readouts">
        <div><span>峰值 Decode</span><b>{fmt(peak, 1)} <small>tok/s</small></b></div>
        <div><span>前缀命中</span><b>{fmt(pct(cached, input), 1)} <small>%</small></b></div>
        {data?.native ? (
          <div><span>活跃请求</span><b>{fmt(data.native.requests.active)}{concurrency != null && <small>/ {fmt(concurrency)}</small>}</b></div>
        ) : (
          <div><span>成功请求</span><b>{fmt(rows.length)} <small>次</small></b></div>
        )}
        <div><span>累计输出</span><b>{fmt(totals.output)} <small>tokens</small></b></div>
      </div>
    </div>
  </>
}
