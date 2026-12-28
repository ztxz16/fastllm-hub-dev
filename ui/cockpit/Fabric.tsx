import { useEffect, useRef, useState, type CSSProperties } from 'react'
import { ArrowLeft, ArrowRight, Cpu, Expand, Gauge, MemoryStick, Minimize, Pause, Play, Radio, RotateCcw, Waypoints } from 'lucide-react'
import type { Gpu, Metrics } from '../api'
import { home, Surface } from './Surface'
import './fabric.css'

type Host = NonNullable<Metrics['hardware']>
type Reading = number | null | undefined
const cpuArt = new URL('./cpu.webp', import.meta.url).href
const ramArt = new URL('./ram.webp', import.meta.url).href
const cardArt = new URL('./gpu.webp', import.meta.url).href
const level = (v: Reading, unit = '%') => v == null ? '—' : Math.round(v) + unit
const gib = (v: number) => (v / 1024).toFixed(1)
const ram = (used: Reading, total: Reading) => used == null || !total ? '—' : gib(used) + ' / ' + gib(total) + ' GiB'
const portion = (used: Reading, total: Reading) => used == null || !total ? null : Math.min(100, used * 100 / total)
const flow = (v: Reading) => v == null ? '—' : v >= 1000 ? (v / 1000).toFixed(2) + ' GB/s' : v + ' MB/s'
const types: Record<string, string> = {
  PIX: '至多一个 PCIe 桥', PXB: '多个 PCIe 桥', PHB: '经 PCIe 主机桥',
  NODE: '同一 NUMA 节点的多个主机桥', SYS: '跨 NUMA 节点', SOC: '跨处理器互连',
}
function explain(code?: string) {
  return !code ? '路径未上报' : code.startsWith('NV') ? 'NVLink × ' + code.slice(2) : types[code] || code
}
function link(hw: Host | null | undefined, a: string, b: string) {
  return hw?.links?.find(p => (p.a === a && p.b === b) || (p.a === b && p.b === a))?.kind
}

function Lane({ value, reverse }: { value: Reading; reverse: boolean }) {
  const intensity = Math.min(1, Math.log10(1 + (value ?? 0)) / 4.6)
  const color = reverse ? 'tx' : 'rx'
  return <div className={'net-lane ' + color + (value ? ' hot' : '')}
    style={{ '--period': (2.1 - 1.62 * intensity) + 's', '--light': .38 + .62 * intensity } as CSSProperties}>
    <div className="net-lines"><i /><i /><i /></div>
    <span>{reverse ? <ArrowLeft /> : <ArrowRight />} {reverse ? 'TX' : 'RX'} <b>{flow(value)}</b></span>
  </div>
}

function Meter({ name, value, text }: { name: string; value: Reading; text?: string }) {
  return <div className="net-meter">
    <div>{name}<b>{text ?? level(value)}</b></div>
    <div className="net-scale"><i style={{width: (value ?? 0) + '%'}} /></div>
  </div>
}

function Matrix({ hw, current, select }: { hw: Host; current: string; select: (id: string) => void }) {
  const [pair, setPair] = useState<string>()
  const other = hw.gpus.find(g => g.index !== current && g.index === pair) ?? hw.gpus.find(g => g.index !== current)!
  const kind = link(hw, current, other.index)
  return <div className="net-matrix">
    <div>
      <strong>GPU {current}  ↔  GPU {other.index}</strong>
      <p>{kind && <b>{kind}　</b>}{explain(kind)}</p>
      <small>点击单元格查看路径。连接类型不代表实时通信或 P2P 已启用。</small>
    </div>
    <div className="net-edges"><table>
      <thead><tr><th>GPU</th>{hw.gpus.map(g => <th key={g.index}>{g.index}</th>)}</tr></thead>
      <tbody>{hw.gpus.map(a => <tr key={a.index}><th>{a.index}</th>{hw.gpus.map(b => {
        const code = link(hw, a.index, b.index)
        return <td key={b.index}>{a.index === b.index ? '·' :
          <button title={explain(code)} className={code?.startsWith('NV') ? 'nv' : ''}
            aria-label={'GPU ' + a.index + ' 到 GPU ' + b.index + ' ' + explain(code)}
            aria-pressed={a.index === current && b.index === other.index}
            onClick={() => { select(a.index); setPair(b.index) }}>{code ?? '—'}</button>}</td>
      })}</tr>)}</tbody>
    </table></div>
  </div>
}

function Bus({ gpu }: { gpu: Gpu }) {
  const { pcie_gen: gen, pcie_width: width, pcie_max_gen: max, pcie_max_width: lanes } = gpu
  return <div className="net-bus" title={[
    gpu.pci_bus, max && lanes ? '上限 Gen ' + max + ' ×' + lanes : null, '显卡 PCIe 端口总量，包含其他进程及设备',
  ].filter(Boolean).join(' · ')}>
    <Lane reverse={false} value={gpu.rx_mbps} />
    <div className="net-protocol">{gen && width ? 'PCIe ' + gen + '.0 ×' + width : 'PCIe · 未上报'}</div>
    <Lane reverse value={gpu.tx_mbps} />
  </div>
}

function PeerLinks({ hw, cards, selected }: { hw: Host; cards: Gpu[]; selected: Gpu }) {
  const y = (g: Gpu) => (cards.indexOf(g) + .5) * 100 / cards.length
  return <div className="net-peers" aria-hidden="true">
    <svg viewBox="0 0 100 100" preserveAspectRatio="none">
      {cards.map((g, i) => {
        const type = link(hw, selected.index, g.index)
        if (!type || g === selected) return null
        const edge = 84 + i * 4
        return <path key={g.index} d={`M 0 ${y(selected)} H ${edge} V ${y(g)} H 0`}
          className={type.startsWith('NV') ? 'nv' : ''} vectorEffect="non-scaling-stroke" />
      })}
    </svg>
    {cards.map(g => <span key={g.index} style={{ top: y(g) + '%' }}
      title={g === selected ? '当前显卡' : explain(link(hw, selected.index, g.index))}>
      {g === selected ? 'GPU ' + g.index : link(hw, selected.index, g.index) ?? '—'}
    </span>)}
  </div>
}

type Props = { data?: Metrics; stale: boolean; sampling: string; selected?: string; select: (id: string) => void }
export function Fabric({ data, stale, sampling, selected, select }: Props) {
  const [expanded, expand] = useState(false)
  const [paused, pause] = useState(false)
  const [pose, point] = useState(home)
  const [matrix, toggle] = useState(false)
  const panel = useRef<HTMLDivElement>(null)
  const drag = useRef<{ x: number; y: number; pose: typeof home } | null>(null)
  const hw = data?.hardware
  const gpus = hw?.gpus ?? []
  const index = Math.max(0, gpus.findIndex(g => g.index === selected))
  const chosen = gpus[index]
  const group = Math.floor(index / 4) * 4
  const shown = gpus.slice(group, group + 4)
  const cpu = hw?.processor?.replace(/\(R\)|\(TM\)/gi,'').replace(/\s+/g, ' ') || '系统处理器'
  const memory = portion(hw?.used, hw?.total)
  const devices = [{ id:'cpu', usage: hw?.cpu }, { id:'ram', usage: memory }, ...shown.map(g => ({ id:g.index, usage:g.util, fan:g.fan }))]
  const sceneClass = 'net-scene' + (paused || stale ? ' frozen' : '') + (shown.length > 2 ? ' dense' : '')
  const peer = shown.length === 2 ? link(hw, shown[0].index, shown[1].index) : undefined
  const noGpu = !shown.length
  useEffect(() => {
    if (!expanded) return
    const exit = (e: KeyboardEvent) => { if (e.key === 'Escape') { e.stopPropagation(); expand(false) } }
    window.addEventListener('keydown', exit, true)
    panel.current?.scrollIntoView({ block: 'start' })
    return () => window.removeEventListener('keydown', exit, true)
  }, [expanded])
  return <div className={'net' + (expanded ? ' expanded' : '')} ref={panel}>
    <div className="net-bar">
      <div className={'net-state' + (stale ? ' late' : '')}><Radio />{sampling}</div>
      {gpus.length > 1 && <button aria-pressed={matrix} onClick={() => toggle(!matrix)}><Waypoints />互连矩阵</button>}
      <button title={paused ? '恢复动画' : '暂停动画'} aria-label={paused ? '恢复动画' : '暂停动画'} onClick={() => pause(!paused)}>
        {paused ? <Play /> : <Pause />}
      </button>
      <button title="复位视角" aria-label="复位视角" onClick={() => point(home)}><RotateCcw /></button>
      <button title={expanded ? '收起拓扑 (Esc)' : '放大拓扑'} aria-label={expanded ? '收起拓扑' : '放大拓扑'}
        onClick={() => expand(!expanded)}>{expanded ? <Minimize /> : <Expand />}</button>
    </div>
    {gpus.length > 2 && <div className="net-list">{gpus.map(g => <button key={g.index} onClick={() => select(g.index)}
      aria-pressed={g.index === chosen.index}>GPU {g.index} · {level(g.util)}</button>)}</div>}
    <div className={sceneClass + (noGpu ? ' no-gpu' : '')} style={{ '--rows': Math.max(1, shown.length) } as CSSProperties}
      onPointerDown={e => {
        if (e.button || (e.target as HTMLElement).closest('button')) return
        drag.current = {x:e.clientX, y:e.clientY, pose}
        e.currentTarget.setPointerCapture(e.pointerId)
      }}
      onLostPointerCapture={() => {drag.current=null}}
      onPointerMove={e => {
        const p = drag.current
        if (p && e.currentTarget.hasPointerCapture(e.pointerId)) point({
          x: p.pose.x + (e.clientX-p.x)*.009, y: Math.max(-1.32,Math.min(.75,p.pose.y+(e.clientY-p.y)*.009)),
        })
      }}
      onDoubleClick={() => point(home)}>
      <Surface devices={devices} pose={pose} paused={paused || stale} />
      <div className="net-host">
        <div className="net-unit">
          <div className="net-label">
            <div className="net-id"><Cpu />CPU <strong>{level(hw?.cpu)}</strong></div>
            <h3 title={cpu}>{cpu}</h3>
            <div className="net-detail">{level(hw?.threads, ' 线程')} · {hw?.arch || 'HOST'}</div>
            <div className="net-scale"><i style={{width: (hw?.cpu ?? 0) + '%'}} /></div>
          </div>
          <div className="net-model">
            <div className="net-orbit" style={{'--amount': (hw?.cpu ?? 0) * 3.6 + 'deg'} as CSSProperties} />
            <img src={cpuArt} alt="" draggable={false} />
          </div>
        </div>
        <div className="net-unit net-ram">
          <div className="net-label">
            <div className="net-id"><MemoryStick />内存 <strong>{level(memory)}</strong></div>
            <h3>{ram(hw?.used, hw?.total)}</h3>
            <div className="net-detail">可用 {hw?.total && hw.used != null ? gib(hw.total - hw.used) + ' GiB' : '—'}</div>
            <div className="net-scale"><i style={{width: (memory ?? 0) + '%'}} /></div>
          </div>
          <div className="net-model">
            <div className="net-orbit" style={{'--amount': (memory ?? 0) * 3.6 + 'deg'} as CSSProperties} />
            <img src={ramArt} alt="" draggable={false} />
          </div>
        </div>
      </div>
      <div className="net-stack">
        {!shown.length && <div className="net-none">{hw ? hw.gpu_available === false ? 'GPU 采集不可用' : '未发现可见显卡' : '等待硬件采样'}</div>}
        {shown.map(g => {
          const title = g.name.replace(/^NVIDIA /,'').replace(' Blackwell','')
          const active = chosen.index === g.index
          return <div key={g.index} className={'net-row' + (active ? ' current' : '')}>
            <Bus gpu={g} />
            <div className="net-model net-gpu-model">
              <div className="net-orbit" style={{'--amount': (g.util ?? 0) * 3.6 + 'deg'} as CSSProperties} />
              <img src={cardArt} alt="" draggable={false} />
            </div>
            <button className="net-label" aria-pressed={active} onClick={() => select(g.index)} title={g.name}>
              <div className="net-id"><Gauge /> GPU {g.index} <strong>{level(g.util)}</strong></div>
              <h3>{title}</h3>
              <div className="net-detail">{level(g.temp,' °C')}　{level(g.power,' W')}　{level(g.clock,' MHz')}</div>
              <Meter name="显存" value={portion(g.used,g.total)} text={ram(g.used,g.total)} />
            </button>
          </div>
        })}
        {hw && shown.length > 2 && <PeerLinks hw={hw} cards={shown} selected={chosen} />}
        {shown.length === 2 && <button className={'net-peer' + (!peer ? ' unknown' : peer.startsWith('NV') ? ' nv' : '')}
          onClick={() => toggle(!matrix)} title={explain(peer)}>{peer ? peer.startsWith('NV') ? explain(peer) : <>{peer}<span> · {explain(peer)}</span></> : '卡间路径未上报'}</button>}
      </div>
    </div>
    <div className="net-legend">
      <span className="rx">→ RX 接收</span><span className="tx">← TX 发送</span>
      <span>显卡 PCIe 端口总量 · 含其他进程</span>
      <span className="net-hint">{stale ? '等待读数更新' : paused ? '动画已暂停' : '拖动旋转 · 双击复位'}</span>
    </div>
    {hw && chosen && gpus.length > 1 && matrix && <Matrix hw={hw} current={chosen.index} select={select} />}
  </div>
}
