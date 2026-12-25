import { fmt, hardware, describe, type BenchReport } from './bench'

export function draw(canvas: HTMLCanvasElement, r: BenchReport, en: boolean) {
  const w = 1200,
    h = 858
  canvas.width = w * 1.5
  canvas.height = h * 1.5
  const c = canvas.getContext('2d')!
  c.scale(1.5, 1.5)
  const ink = '#eff9fd',
    mid = '#a2b9c6',
    sub = '#7a99ab',
    mint = '#62efd0',
    blue = '#87bcff',
    teal = '#154846',
    bg = '#091827'
  function box(x: number, y: number, w: number, h: number, color: string, radius = 0) {
    c.fillStyle = color
    c.beginPath()
    c.roundRect(x, y, w, h, radius)
    c.fill()
  }
  function text(
    v: string,
    x: number,
    y: number,
    size: number,
    color = ink,
    bold = 500,
    max = 1090,
    right = false,
  ) {
    c.fillStyle = color
    c.textAlign = right ? 'right' : 'left'
    c.font = bold + ' ' + size + 'px "Inter","Segoe UI","Microsoft YaHei","Noto Sans CJK SC",sans-serif'
    c.fillText(v, x, y, max)
  }
  const t = (cn: string, us: string) => (en ? us : cn)
  const a = r.rounds[0],
    v = r.median
  box(0, 0, w, h, bg)
  for (let i = 0; i < 3; i++) box(56 + i * 11, 51 - i * 6, 7, 16 + i * 6, mint, 3)
  text('FastLLM Hub', 100, 66, 28, ink, 700)
  text('v' + r.hub + '   /   ' + r.os, 300, 65, 20, mid)
  text(
    t('本地自测  ·  未经独立认证', 'LOCAL TEST  ·  UNVERIFIED') + '    /    ' + r.date,
    1142,
    64,
    19,
    mid,
    600,
    600,
    true,
  )
  const model = r.model + (r.quant && !r.model.includes(r.quant) ? ' · ' + r.quant : '')
  text(model, 54, 143, 48, ink, 700)
  text(hardware(r), 56, 188, 26, mid, 500)
  text(describe(r, en), 56, 226, 22, mid)
  box(56, 264, 1088, 220, '#112939', 22)
  text(t('单路生成  /  第 2–4 轮中位数', 'DECODE  /  MEDIAN OF ROUNDS 2–4'), 84, 313, 21, mint, 600, 415)
  text(fmt(v.decode), 80, 410, 90, ink, 700, 300)
  text('tok/s', 411, 406, 26, mid)
  text(
    'TTFT  ' + fmt(v.ttft, 2) + ' ms     ·     ' + t('命中 ', 'Hit ') + fmt(v.hit * 100) + '%',
    86,
    453,
    21,
    mid,
  )
  const peak = Math.max(...r.rounds.map((s) => s.decode))
  r.rounds.forEach((q, i) => {
    const y = 305 + i * 45
    text('0' + (i + 1), 579, y + 7, 18, mid, 600)
    box(620, y - 9, 366, 17, '#213f51', 6)
    box(620, y - 9, Math.max(2, (366 * q.decode) / peak), 17, i ? mint : blue, 6)
    text(fmt(q.decode), 1106, y + 7, 20, i ? ink : blue, 600, 110, true)
  })
  text(t('第 1 轮', 'ROUND 1'), 58, 545, 21, blue, 700)
  text('Prefill ≈ ' + fmt(a.prefill) + ' tok/s', 266, 545, 24, ink, 600)
  text('TTFT   ' + fmt(a.ttft, 2) + ' ms', 625, 545, 24, ink, 600)
  text(t('命中 ', 'Hit ') + a.cached + ' / ' + a.prompt, 1140, 545, 22, mid, 600, 230, true)
  box(56, 580, 1088, 1, '#254151')
  text(t('输入 / 轮', 'INPUT / ROUND'), 58, 627, 19, sub, 600)
  text(t('输出  ·  共四轮', 'OUTPUT  ·  FOUR ROUNDS'), 365, 627, 19, sub, 600)
  text(t('前缀缓存', 'PREFIX CACHE'), 880, 627, 19, sub, 600)
  text(a.prompt + ' tokens', 56, 673, 29, ink, 600)
  text(r.rounds.map((v) => v.tokens).join('   /   '), 363, 673, 29, ink, 600)
  text(r.config.prefix == null ? '—' : r.config.prefix ? 'ON' : 'OFF', 879, 673, 29, ink, 600)
  text(
    t(
      '内置固定输入 · 单路串行 · 温度 0 · 输出上限 128 · Prefill 按未命中输入 / TTFT 估算',
      'Built-in prompt · 1 stream · T=0 · max 128 · Prefill estimated as uncached tokens / TTFT',
    ),
    58,
    735,
    20,
    mid,
  )
  box(56, 767, 1088, 1, teal)
  text('fastllm.com.cn', 56, 822, 29, mint, 700)
  text('FASTLLM   /   BENCHMARK   01', 1144, 820, 18, mid, 600, 590, true)
}
