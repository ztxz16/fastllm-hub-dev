import { BenchCard } from './BenchCard'
import { workload, type BenchReport } from './bench'
import { runBench } from './runBench'
import type { Replay } from './useReplay'
import { Comparison } from './Comparison'
import { useEffect, useState, useRef } from 'react'
import {
  Activity,
  Cpu,
  Gauge,
  ArrowUpRight,
  ChevronLeft,
  ChevronRight,
  Info,
  Timer,
  Zap,
  Layers3,
  MessagesSquare,
  RefreshCw,
  LineChart,
  ChartNoAxesColumn,
} from 'lucide-react'
import { call, pollVisible, type Metrics, type StudioState } from './api'
import { modelLabel, toRow, summarize, type Row, peakMin, sources, success } from './metrics'
import { Cockpit } from './cockpit/Cockpit'
import './dashboard.css'
import './cockpit/race.css'

const number = (n: number | null, digits = 0) =>
  n == null
    ? '—'
    : n.toLocaleString('en-US', { minimumFractionDigits: digits, maximumFractionDigits: digits })
const clock = (t: number) =>
  new Date(t).toLocaleTimeString('zh-CN', {
    hour: '2-digit',
    minute: '2-digit',
    second: '2-digit',
    hour12: false,
  })
const ranges = [
  [15, '15 分钟'],
  [60, '1 小时'],
  [1440, '24 小时'],
] as const
const time = (n: number) => (n >= 1000 ? (n / 1000).toFixed(2) + ' s' : n + ' ms')
const count = 8

function Plot({ rows, metric, hover }: { rows: Row[]; metric: 'decode' | 'prefill'; hover: number }) {
  const isDecode = metric === 'decode'
  const values = rows.map((r) => r[metric])
  const max = Math.max(0, ...values.map((v) => v ?? 0))
  const position = (i: number) => (rows.length === 1 ? 50 : (100 * i) / (rows.length - 1))
  const y = (v: number) => 92 - (v / (max || 1)) * 78
  const segments: { x: number; y: number }[][] = []
  let segment: { x: number; y: number }[] = []
  values.forEach((v, i) => {
    if (v == null) {
      segment = []
      return
    }
    if (!segment.length) segments.push(segment)
    segment.push({ x: position(i), y: y(v) })
  })
  const selected = values[hover]
  return (
    <div className={'db-lane ' + metric}>
      <div className="db-caption">
        <b>
          <i />
          {isDecode ? 'Decode' : '有效 Prefill'}
        </b>
        <span>
          {number(selected, isDecode ? 1 : 0)} <small>tok/s</small>
        </span>
      </div>
      <div className="db-plot">
        <svg className="db-curve" viewBox="0 0 100 100" preserveAspectRatio="none" aria-hidden="true">
          <defs>
            <linearGradient id={'fill-' + metric} x1="0" y1="0" x2="0" y2="1">
              <stop stopColor="currentColor" stopOpacity=".22" />
              <stop offset="1" stopColor="currentColor" stopOpacity=".015" />
            </linearGradient>
          </defs>
          {[14, 53, 92].map((y) => (
            <line
              key={y}
              x1="0"
              x2="100"
              y1={y}
              y2={y}
              stroke="#e3ebe9"
              vectorEffect="non-scaling-stroke"
              strokeDasharray={y === 92 ? '0' : '3 4'}
            />
          ))}
          {segments.map((pts, i) => {
            const path = pts.map((p) => p.x + ',' + p.y).join(' ')
            return (
              <g key={i}>
                <polygon
                  points={pts[0].x + ',92 ' + path + ' ' + pts[pts.length - 1].x + ',92'}
                  fill={'url(#fill-' + metric + ')'}
                />
                <polyline
                  points={path}
                  fill="none"
                  stroke="currentColor"
                  strokeWidth="2"
                  vectorEffect="non-scaling-stroke"
                  strokeLinejoin="round"
                />
              </g>
            )
          })}
        </svg>
        {values.map((v, i) =>
          v != null && (rows.length <= 40 || i === hover || (!values[i - 1] && !values[i + 1])) ? (
            <i
              key={i}
              className={i === hover ? 'dot focus' : 'dot'}
              style={{ left: position(i) + '%', top: y(v) + '%' }}
            />
          ) : null,
        )}
        <div className="db-needle" style={{ left: position(hover) + '%' }} />
        {!max && <small className="db-none">暂无可计算的样本</small>}
        <div className="db-axis">
          {max > 0 && <span>{number(max, isDecode ? 1 : 0)}</span>}
          <span>0</span>
        </div>
      </div>
    </div>
  )
}
function Trends({ rows }: { rows: Row[] }) {
  const [selected, pick] = useState<number>()
  const i = selected == null ? rows.length - 1 : Math.max(0, Math.min(selected, rows.length - 1))
  const current = rows[i]
  return (
    <div className="db-trends">
      <div className="db-title">
        <h2>
          <LineChart />
          吞吐趋势
        </h2>
        <span>
          {i === rows.length - 1 ? '最近一轮' : '第 ' + (i + 1) + ' 轮'} · {clock(current.at)}
        </span>
      </div>
      <div className="db-graph">
        <Plot rows={rows} metric="prefill" hover={i} />
        <Plot rows={rows} metric="decode" hover={i} />
        <div
          className="db-target"
          role="slider"
          tabIndex={0}
          aria-label="按请求查看吞吐"
          aria-valuemin={1}
          aria-valuemax={rows.length}
          aria-valuenow={i + 1}
          aria-valuetext={
            clock(current.at) + ' Prefill ' + number(current.prefill) + ' Decode ' + number(current.decode, 1)
          }
          onKeyDown={(e) => {
            if (e.key === 'ArrowLeft' || e.key === 'ArrowRight') {
              e.preventDefault()
              pick(Math.min(rows.length - 1, Math.max(0, i + (e.key === 'ArrowLeft' ? -1 : 1))))
            }
          }}
          onPointerMove={(e) => {
            const box = e.currentTarget.getBoundingClientRect()
            pick(Math.round(Math.min(1, Math.max(0, (e.clientX - box.left) / box.width)) * (rows.length - 1)))
          }}
          onPointerLeave={(e) => {
            if (e.pointerType === 'mouse') pick(undefined)
          }}
          onClick={(e) => {
            const box = e.currentTarget.getBoundingClientRect()
            pick(Math.round(((e.clientX - box.left) * (rows.length - 1)) / box.width))
          }}
        />
      </div>
      <div className="db-times">
        {rows.length > 1 ? (
          <>
            <span>{clock(rows[0].at)}</span>
            <span>按请求顺序 · 共 {rows.length} 轮</span>
            <span>{clock(rows.at(-1)!.at)}</span>
          </>
        ) : (
          <span>完成更多对话后可查看趋势</span>
        )}
      </div>
    </div>
  )
}

function Hardware({ data }: { data?: Metrics }) {
  const hw = data?.hardware
  const kv = data?.engine?.kv
  const native = data?.native
  const spec = native?.speculative
  const pct = (n: number | null, d: number | null) => (n != null && d ? number((n * 100) / d, 1) + '%' : '—')
  const memory = (used: number | null, total: number | null) =>
    used != null && total ? number(used / 1024, 1) + ' / ' + number(total / 1024, 1) + ' GiB' : '—'
  const metric = (n: number | null | undefined, unit: string) => (n != null ? number(n) + unit : '—')
  return (
    <div className="db-panel db-hw">
      <div className="db-title">
        <h2>
          <Cpu />
          推理服务
        </h2>
        <span>{hw ? '采样于 ' + clock(hw.at) : '正在采样'}</span>
      </div>
      <div className="db-hw-grid">
        {hw?.gpus.length ? (
          hw.gpus.map((g) => (
            <div key={g.index}>
              <strong>
                GPU {g.index} · {g.name.replace('NVIDIA ', '').replace(' Blackwell', '')}
              </strong>
              <span>
                利用率 {metric(g.util, '%')}　{metric(g.power, ' W')}　{metric(g.temp, ' °C')}
              </span>
              <span>显存 {memory(g.used, g.total)}</span>
            </div>
          ))
        ) : (
          <div>
            <strong>GPU</strong>
            <span>{hw ? '未获取设备指标' : '采集中'}</span>
          </div>
        )}
        <div>
          <strong>系统资源</strong>
          <span>CPU {metric(hw?.cpu, '%')}</span>
          <span>内存 {hw ? memory(hw.used, hw.total) : '—'}</span>
        </div>
        <div>
          <strong>KV Cache{data?.engine?.prefix_cache === false ? ' · 前缀复用已关闭' : ''}</strong>
          <span>
            {native?.kv.capacity_tokens != null
              ? '逻辑容量 ' + number(native.kv.capacity_tokens) + ' tokens'
              : kv
                ? number(kv.capacity) + ' tokens · 每页 ' + kv.page_size
                : data?.engine
                  ? '容量未上报'
                  : '等待模型'}
          </span>
          <span>
            {native?.kv.active_tokens != null
              ? '活跃 ' +
                number(native.kv.active_tokens) +
                ' · 空闲槽前缀 ' +
                number(native.kv.retained_tokens)
              : kv
                ? '已预留 ' + number(kv.allocated_mib, 1) + ' MiB'
                : '实时占用未上报'}
          </span>
        </div>
      </div>
      {native ? (
        <div className="db-hw-grid db-native">
          <div>
            <strong>{native.engine} · 本次启动累计</strong>
            <span>
              运行 {number(native.requests.active)}　成功 {number(native.requests.succeeded)}
            </span>
            <span>
              失败 {number(native.requests.failed)}　拒绝 {number(native.requests.rejected)}
            </span>
          </div>
          <div>
            <strong>前缀命中 {pct(native.tokens.cached, native.tokens.input)}</strong>
            <span>
              命中 {number(native.tokens.cached)} / {number(native.tokens.input)}
            </span>
            <span>输出 {number(native.tokens.output)} tokens</span>
          </div>
          {spec && spec.method !== 'none' && (
            <div>
              <strong>
                {spec.method.toUpperCase()}{' '}
                {spec.proposed == null ? '未上报草稿统计' : spec.proposed === 0 ? '尚未生成草稿' : '接受率 ' + pct(spec.accepted, spec.proposed)}
              </strong>
              <span>
                {spec.proposed == null ? '无法确认推测是否生效' : spec.proposed === 0
                  ? '本次启动还没有推测记录' : '接受 ' + number(spec.accepted) + ' / ' + number(spec.proposed)}
              </span>
              <span>最近解码批量 {number(native.batch.last_decode)}</span>
            </div>
          )}
          {(native.graph.batch_replays != null || native.graph.prefill_rows != null) && (
            <div>
              <strong>CUDA Graph</strong>
              <span>批量回放 {number(native.graph.batch_replays)} 次</span>
              <span>预填充回放 {number(native.graph.prefill_rows)} 行</span>
            </div>
          )}
        </div>
      ) : data?.engine?.metrics_schema === 1 ? (
        <div className="db-native">暂未取得引擎快照</div>
      ) : null}
    </div>
  )
}

export function Dashboard({
  info,
  go,
  replay,
  dismiss,
  racing,
}: {
  info: StudioState
  racing: boolean
  replay?: Replay
  dismiss: () => void
  go: (page: 'chat' | 'library' | 'runtime') => void
}) {
  const [minutes, setRange] = useState(1440)
  const [source, filter] = useState('')
  const [testing, test] = useState(false)
  const [notice, report] = useState('')
  const [card, show] = useState<BenchReport>()
  const [round, step] = useState(0)
  const stop = useRef<AbortController | undefined>(undefined)
  const comparing = replay?.phase === 'waiting' || replay?.phase === 'running'
  useEffect(
    () => () => {
      stop.current?.abort()
    },
    [],
  )
  async function run(total: number) {
    if (comparing || testing) return
    const controller = new AbortController()
    stop.current = controller
    test(true)
    report('')
    show(undefined)
    try {
      const card = await runBench(info, total, controller.signal, step)
      if (controller.signal.aborted) return
      if (card) show(card)
      filter('benchmark')
      setModel(info.engine.id!)
      setRange(1440)
      move(0)
      setRefresh((v) => v + 1)
    } catch (e) {
      if (!controller.signal.aborted) report(String(e))
    } finally {
      test(false)
      step(0)
    }
  }
  const [model, setModel] = useState('')
  const [data, update] = useState<Metrics>()
  const [error, fail] = useState(false)
  const [page, move] = useState(0)
  const [refresh, setRefresh] = useState(0)
  useEffect(() => {
    // The first read after an idle period queues a fresh hardware probe.
    // Retrieve it promptly without busy-polling nodes that lack telemetry.
    let warming = false
    return pollVisible(
      (signal) => call('metrics.recent', null, signal),
      (next) => {
        update(next)
        fail(false)
        if (racing && (!next.hardware || next.at - next.hardware.at > 10000)) {
          if (!warming) {
            warming = true
            return 550
          }
        } else warming = false
        return next.phase ? 650 : racing ? 1200 : 2400
      },
      () => fail(true),
    )
  }, [refresh, racing])
  const window =
    data?.samples.filter(
      (r) =>
        r.at >= data.at - minutes * 60000 &&
        (!model || r.model === model) &&
        (!source || r.source === source),
    ) ?? []
  const totals = summarize(window)
  const { rows, input, output, cached, ttft, peak, prefill, decode, p50, p95, timed } = totals
  const errors = window.filter((r) => !success(r))
  const cancelled = errors.filter((r) => r.finish === 'cancelled').length
  const byTime = window.map(toRow)
  const active = info.models.find((m) => m.id === info.engine.id)
  const ready = info.engine.status === 'ready'
  const activity = data?.phase === 'decode' ? '生成中' : data?.phase === 'prefill' ? '读取中' : data?.phase ? '推理中' : '就绪'
  const nodeLabel = [
    active?.name ?? '暂无运行模型',
    data?.phase && data.source && (sources[data.source] ?? data.source),
    ready && info.engine.device,
    ready ? activity : active && (info.engine.status === 'stopping' ? '停止中' : '加载中'),
  ].filter(Boolean).join(' · ')
  const pages = Math.max(1, Math.ceil(byTime.length / count)),
    current = Math.min(pages - 1, page)
  const rowList = byTime
    .slice()
    .reverse()
    .slice(current * count, (current + 1) * count)
  const cards = [
    {
      title: '平均 Decode',
      value: decode,
      digits: 1,
      Icon: Activity,
      hint: '生成 ' + number(output) + ' tokens',
    },
    {
      title: '有效 Prefill',
      value: prefill,
      digits: 0,
      Icon: Layers3,
      hint: '新输入 ' + number(input - cached) + ' tokens',
    },
    { title: '峰值 Decode', value: peak, digits: 1, Icon: Zap, hint: '单轮输出 ≥ ' + peakMin + ' tokens' },
    {
      title: '首字延迟',
      value: ttft,
      digits: 0,
      Icon: Timer,
      hint: 'P50 ' + number(p50) + ' / P95 ' + number(p95) + ' ms',
    },
  ]
  const hardware = racing ? (
    <details className="race-more">
      <summary>引擎与硬件明细</summary>
      <Hardware data={data} />
    </details>
  ) : <Hardware data={data} />
  return (
    <section className="db">
      <div className="db-tools">
        <div>
          <h1>{racing ? '推理座舱' : '推理概览'}</h1>
          <button className="db-node" onClick={() => go('runtime')} title={nodeLabel}>
            <span className={ready ? 'on' : ''} />
            {racing ? <span className="db-running">{nodeLabel}</span> : nodeLabel}
            <ArrowUpRight />
          </button>
        </div>
        <div className="db-filters">
          <select
            aria-label="按来源筛选"
            value={source}
            onChange={(e) => {
              filter(e.target.value)
              move(0)
            }}
          >
            <option value="">全部来源</option>
            {Object.entries(sources).map(([k, v]) => (
              <option key={k} value={k}>
                {v}
              </option>
            ))}
          </select>
          <select
            aria-label="按模型筛选"
            value={model}
            onChange={(e) => {
              setModel(e.target.value)
              move(0)
            }}
          >
            <option value="">全部模型</option>
            {info.models.map((m) => (
              <option key={m.id} value={m.id}>
                {modelLabel(m)}
              </option>
            ))}
          </select>
          <div>
            {ranges.map(([v, label]) => (
              <button
                key={v}
                aria-pressed={minutes === v}
                onClick={() => {
                  setRange(v)
                  move(0)
                }}
              >
                {label}
              </button>
            ))}
          </div>
          <button className="fh-icon" aria-label="刷新指标" onClick={() => setRefresh((v) => v + 1)}>
            <RefreshCw />
          </button>
        </div>
      </div>
      {(error || data?.saved === false) && (
        <div className="fh-error">
          {error ? '无法刷新指标，正在重新连接。' : '指标暂时保存在内存中，无法写入数据目录。'}
        </div>
      )}
      {racing ? (
        <Cockpit data={data} info={info} totals={totals} disconnected={error} />
      ) : (
        <div className="db-stats">
          {cards.map(({ title, value, digits, Icon, hint }, idx) => (
            <div key={title}>
              <div>
                <Icon />
                {title}
              </div>
              <div className="db-value">
                {number(value, digits)}
                <small>{idx === 3 ? 'ms' : 'tok/s'}</small>
              </div>
              <small>{hint}</small>
            </div>
          ))}
        </div>
      )}
      <div className="db-monitor">
        <span>
          {`共 ${window.length} 次　成功 ${rows.length}　失败 ${errors.length - cancelled}　取消 ${cancelled}　有效 TTFT ${timed}`}
        </span>
        <button
          className="fh-btn"
          disabled={!ready || comparing || testing || !!data?.phase}
          onClick={() => run(1)}
          title="固定提示词，温度 0，最多生成 128 tokens"
        >
          <Gauge />
          {testing ? '测试中…' : '性能测试'}
        </button>
        {testing ? (
          <button
            className="fh-text"
            onClick={() => {
              stop.current?.abort()
            }}
          >
            第 {round} 轮 · 停止
          </button>
        ) : (
          <button
            className="fh-btn"
            disabled={!ready || comparing || !!data?.phase || !info.engine.plan || !info.engine.instance}
            onClick={() => run(workload.rounds)}
            title="固定输入连续测试 4 次，本地生成速度图和可复现报告"
          >
            四轮测速出图
          </button>
        )}
      </div>
      {replay?.card && <Comparison task={replay} close={dismiss} />}
      {card && <BenchCard value={card} close={() => show(undefined)} />}
      {notice && <div className="fh-error">{notice}</div>}
      {source === 'benchmark' && (
        <div className="db-bench">
          固定英文提示词 · 温度 0 · 输出上限 128 tokens。请对照实际输入、命中量与上下文比较同模型多次测试。
          {rows.length > 1 &&
          rows.at(-1)?.model === rows.at(-2)?.model &&
          rows.at(-1)?.context === rows.at(-2)?.context &&
          rows.at(-1)?.cached === rows.at(-2)?.cached &&
          rows.at(-1)?.prompt === rows.at(-2)?.prompt &&
          rows.at(-1)?.tokens === rows.at(-2)?.tokens &&
          rows.at(-1)?.decode &&
          rows.at(-2)?.decode
            ? ' 最近两次 Decode 变化 ' +
              ((rows.at(-1)!.decode! / rows.at(-2)!.decode! - 1) * 100).toFixed(1) +
              '%'
            : ''}
        </div>
      )}
      {byTime.length ? (
        <>
          {rows.length > 0 && (
            <div className="db-panel db-summary">
              <Trends key={minutes + model + source} rows={rows} />
              <div className="db-usage">
                <h2>
                  <ChartNoAxesColumn />
                  用量统计
                </h2>
                <div className="db-total">
                  {number(input + output)} <small>tokens</small>
                </div>
                <div className="db-bar">
                  <i style={{ width: (input / (input + output || 1)) * 100 + '%' }} />
                </div>
                <div className="db-detail">
                  <span>
                    <i />
                    输入
                  </span>
                  <b>{number(input)}</b>
                </div>
                <div className="db-detail">
                  <span>
                    <i />
                    输出
                  </span>
                  <b>{number(output)}</b>
                </div>
                <div className="db-detail">
                  <span>缓存命中</span>
                  <b>{input ? number((cached / input) * 100, 1) + '%' : '—'}</b>
                </div>
                <div className="db-detail">
                  <span>累计耗时</span>
                  <b>{time(rows.reduce((r, s) => r + s.elapsed_ms, 0))}</b>
                </div>
              </div>
            </div>
          )}
          {hardware}
          <div className="db-panel db-history">
            <div className="db-title">
              <h2>
                <MessagesSquare />
                近期请求
              </h2>
              <div className="db-page">
                <button aria-label="上一页" onClick={() => move(current - 1)} disabled={!current}>
                  <ChevronLeft />
                </button>
                {current + 1} / {pages}
                <button aria-label="下一页" disabled={current + 1 >= pages} onClick={() => move(current + 1)}>
                  <ChevronRight />
                </button>
              </div>
            </div>
            <div className="db-table">
              <table>
                <thead>
                  <tr>
                    {[
                      '完成时间',
                      '来源',
                      '模型 / 上下文',
                      '输入 / 命中 / 输出',
                      '首字延迟',
                      'Prefill (tok/s)',
                      'Decode (tok/s)',
                      '总耗时',
                      '状态',
                    ].map((t) => (
                      <th key={t}>{t}</th>
                    ))}
                  </tr>
                </thead>
                <tbody>
                  {rowList.map((r, i) => (
                    <tr key={r.at + '-' + i}>
                      <td>{clock(r.at)}</td>
                      <td title={'/v1/' + r.protocol}>{sources[r.source] ?? r.source}</td>
                      <td>
                        {modelLabel(info.models.find((m) => m.id === r.model)) ?? r.model}
                        {r.context ? ' · ' + r.context / 1024 + 'K' : ''}
                      </td>
                      <td>
                        {number(r.prompt)} / {number(r.cached)} / {number(r.tokens)}
                      </td>
                      <td>{r.first ? number(r.first, 1) + ' ms' : '—'}</td>
                      <td>{number(r.prefill)}</td>
                      <td>{number(r.decode, 1)}</td>
                      <td>{time(r.elapsed_ms)}</td>
                      <td>
                        {success(r)
                          ? r.finish === 'length'
                            ? '达上限'
                            : '完成'
                          : r.finish === 'cancelled'
                            ? '取消'
                            : '错误 ' + r.status}
                      </td>
                    </tr>
                  ))}
                </tbody>
              </table>
            </div>
          </div>
        </>
      ) : (
        <>
          {hardware}
          <div className="db-panel db-empty">
            <LineChart />
            <h2>{data ? '当前条件下暂无请求' : '正在获取推理数据'}</h2>
            <p>{data ? '每轮回复完成后，吞吐趋势和请求明细会自动更新。' : '正在读取运行指标。'}</p>
            {data && (
              <button className="fh-btn primary" onClick={() => go(ready ? 'chat' : 'library')}>
                {ready ? '开始对话' : '前往模型库'}
                <ArrowUpRight />
              </button>
            )}
          </div>
        </>
      )}
      <details className="db-info">
        <summary>
          <Info />
          统计口径 · 最近 24 小时最多 512 轮 · 速度统计仅含成功且可测的请求
        </summary>
        <p>
          有效 Prefill = 未缓存输入 token 总数 ÷
          相应请求的首字时间总和。服务端首字时间包含分词、排队和首个输出，无法单独反映 GPU 预填充速度。
        </p>
        <p>
          Decode 使用首个到最后一个非空输出片段之间的时间，扣除首个 token 后按总时间加权。峰值取至少输出{' '}
          {peakMin} 个 token 的单轮最高值。过短或无有效时间的样本显示为 —。图中每个点代表一次请求。
        </p>
        <p>
          统计当前 Hub 的聊天、Agent 模型调用、测试和 API
          推理。非流式调用仅统计用量和总耗时。缓存命中表示输入 token 复用比例。时间按当前浏览器所在时区显示。
        </p>
      </details>
    </section>
  )
}
