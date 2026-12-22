import { useEffect, useState } from 'react'
import {
  Activity,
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
import { call, type Metrics, type StudioState } from './api'
import { summarize, type Row, peakMin } from './metrics'
import './dashboard.css'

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
            clock(current.at) +
            ' Prefill ' +
            number(current.prefill) +
            ' Decode ' +
            number(current.decode, 1)
          }
          onKeyDown={(e) => {
            if (e.key === 'ArrowLeft' || e.key === 'ArrowRight') {
              e.preventDefault()
              pick(Math.min(rows.length - 1, Math.max(0, i + (e.key === 'ArrowLeft' ? -1 : 1))))
            }
          }}
          onPointerMove={(e) => {
            const box = e.currentTarget.getBoundingClientRect()
            pick(
              Math.round(Math.min(1, Math.max(0, (e.clientX - box.left) / box.width)) * (rows.length - 1)),
            )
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

export function Dashboard({
  info,
  go,
}: {
  info: StudioState
  go: (page: 'chat' | 'library' | 'runtime') => void
}) {
  const [minutes, setRange] = useState(60)
  const [model, setModel] = useState('')
  const [data, update] = useState<Metrics>()
  const [error, fail] = useState(false)
  const [page, move] = useState(0)
  const [refresh, setRefresh] = useState(0)
  useEffect(() => {
    let active = true,
      timer: ReturnType<typeof setTimeout>
    const poll = async () => {
      let interval = 2400
      try {
        const next = await call('metrics.recent', null)
        if (active) {
          update(next)
          fail(false)
          if (next.phase) interval = 650
        }
      } catch {
        if (active) fail(true)
      }
      if (active) timer = setTimeout(poll, interval)
    }
    void poll()
    return () => {
      active = false
      clearTimeout(timer)
    }
  }, [refresh])
  const window =
    data?.samples.filter((r) => r.at >= data.at - minutes * 60000 && (!model || r.model === model)) ?? []
  const { rows, input, output, cached, ttft, peak, prefill, decode } = summarize(window)
  const active = info.models.find((m) => m.id === info.engine.id)
  const ready = info.engine.status === 'ready'
  const pages = Math.max(1, Math.ceil(rows.length / count)),
    current = Math.min(pages - 1, page)
  const rowList = rows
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
    { title: '首字延迟', value: ttft, digits: 0, Icon: Timer, hint: '平均 TTFT · ' + rows.length + ' 轮' },
  ]
  return (
    <section className="db">
      <div className="db-tools">
        <div>
          <h1>推理概览</h1>
          <button className="db-node" onClick={() => go('runtime')}>
            <span className={ready ? 'on' : ''} />
            {active?.name ?? '暂无运行模型'}
            {ready
              ? ' · ' +
                info.engine.device +
                ' · ' +
                (data?.phase === 'decode' ? '生成中' : data?.phase === 'prefill' ? '读取中' : '就绪')
              : active
                ? ' · 加载中'
                : ''}
            <ArrowUpRight />
          </button>
        </div>
        <div className="db-filters">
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
                {m.quant}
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
      {rows.length ? (
        <>
          <div className="db-panel db-summary">
            <Trends key={minutes + model} rows={rows} />
            <div className="db-usage">
              <h2>
                <ChartNoAxesColumn />
                用量统计
              </h2>
              <div className="db-total">
                {number(input + output)} <small>tokens</small>
              </div>
              <div className="db-bar">
                <i style={{ width: (input / (input + output)) * 100 + '%' }} />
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
                <b>{number((cached / input) * 100, 1)}%</b>
              </div>
              <div className="db-detail">
                <span>累计耗时</span>
                <b>{time(rows.reduce((r, s) => r + s.elapsed_ms, 0))}</b>
              </div>
            </div>
          </div>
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
                <button
                  aria-label="下一页"
                  disabled={current + 1 >= pages}
                  onClick={() => move(current + 1)}
                >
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
                      '模型',
                      '输入 / 输出',
                      '首字延迟',
                      'Prefill (tok/s)',
                      'Decode (tok/s)',
                      '总耗时',
                    ].map((t) => (
                      <th key={t}>{t}</th>
                    ))}
                  </tr>
                </thead>
                <tbody>
                  {rowList.map((r, i) => (
                    <tr key={r.at + '-' + i}>
                      <td>{clock(r.at)}</td>
                      <td>Qwen4 · {info.models.find((m) => m.id === r.model)?.quant ?? r.model}</td>
                      <td>
                        {number(r.prompt)} / {number(r.tokens)}
                      </td>
                      <td>{number(r.first, 1)} ms</td>
                      <td>{number(r.prefill)}</td>
                      <td>{number(r.decode, 1)}</td>
                      <td>{time(r.elapsed_ms)}</td>
                    </tr>
                  ))}
                </tbody>
              </table>
            </div>
          </div>
        </>
      ) : (
        <div className="db-panel db-empty">
          <LineChart />
          <h2>{data ? '这个时间段还没有对话' : '正在获取推理数据'}</h2>
          <p>{data ? '每轮回复完成后，吞吐趋势和请求明细会自动更新。' : '正在连接推理节点。'}</p>
          {data && (
            <button className="fh-btn primary" onClick={() => go(ready ? 'chat' : 'library')}>
              {ready ? '开始对话' : '前往模型库'}
              <ArrowUpRight />
            </button>
          )}
        </div>
      )}
      <details className="db-info">
        <summary>
          <Info />
          统计口径 · 最近 24 小时最多 512 轮 · 仅记录成功请求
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
          指标在 FastLLM Hub
          后台采集，覆盖该节点的工作台对话，排除已取消和出错的请求。时间按当前浏览器所在时区显示。
        </p>
      </details>
    </section>
  )
}
