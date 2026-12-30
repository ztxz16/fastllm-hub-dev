import { parseShare, shareBase } from '../core/share.js';
export const fmt = (n, d = 1) => (n === null ? '—' : n.toFixed(d));
export function hardware(r) {
    const labels = r.gpus.map((g) => (g.name || 'GPU') + (g.mib ? ' · ' + fmt(g.mib / 1024) + ' GiB' : '') + (g.sm ? ' · SM' + g.sm : ''));
    return ((labels.length > 1 && new Set(labels).size === 1
        ? labels.length + ' × ' + labels[0]
        : labels.join(' + ')) || 'GPU —');
}
export function describe(r, en) {
    const c = r.config;
    const shared = r.share_code && parseShare(r.share_code);
    const adaptive = shared && shared.options.engine === 'fastmuse' && shared.draft && !shared.options.draft_tokens;
    return [
        r.engine,
        c.mode,
        c.memory,
        c.precision && !['auto', 'native'].includes(c.precision) && c.precision.toUpperCase(),
        'KV ' + c.kv,
        'CTX ' + c.context,
        '×' + c.slots,
        c.speculative === 'off'
            ? en
                ? 'No draft'
                : '无推测'
            : c.speculative + (adaptive ? ' auto:' : ' ×') + c.draft,
        c.gpu_budget_mib ? 'GPU limit ' + fmt(c.gpu_budget_mib / 1024) + ' GiB' : null,
    ]
        .filter(Boolean)
        .join(' · ');
}
export function markdown(r, en) {
    const a = r.rounds[0], v = r.median;
    return [
        '**FastLLM Hub v' + r.hub + ' · ' + r.model + '**',
        hardware(r) + ' · ' + r.os,
        describe(r, en),
        (en ? 'Median of rounds 2–4' : '第 2–4 轮中位数') +
            ' · Decode ' +
            fmt(v.decode) +
            ' tok/s · TTFT ' +
            fmt(v.ttft, 2) +
            ' ms · ' +
            (en ? 'Cache hit' : '缓存命中') +
            ' ' +
            fmt(v.hit * 100) +
            '%',
        (en ? 'Round 1' : '第 1 轮') +
            ' · Prefill≈ ' +
            fmt(a.prefill) +
            ' tok/s · Decode ' +
            fmt(a.decode) +
            ' tok/s · TTFT ' +
            fmt(a.ttft, 2) +
            ' ms',
        '| # | Input | Cached | Output | Decode (tok/s) | TTFT (ms) |',
        '|---|---|---|---|---|---|',
        ...r.rounds.map((x, i) => '| ' + [i + 1, x.prompt, x.cached, x.tokens, fmt(x.decode), fmt(x.ttft, 2)].join(' | ') + ' |'),
        (en
            ? 'Local self-test, unverified · single stream · T=0 · up to 128 tokens'
            : '本地自测，未经独立认证 · 单路串行 · 温度 0 · 输出上限 128 tokens') +
            ' · ' +
            r.date,
        ...(r.command
            ? [
                '',
                '~~~sh',
                r.command,
                '# ' + (en ? 'In another terminal' : '在另一终端运行'),
                'fastllm-hub --connect 8000 bench card --json',
                '~~~',
            ]
            : []),
        ...(r.share_code
            ? [
                '',
                (en ? 'Import in FastLLM Hub' : '导入 FastLLM Hub') + '  ' + r.share_code,
                shareBase + r.share_code,
            ]
            : [r.site]),
    ].join('\n');
}
