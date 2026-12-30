import { fmt, hardware, describe } from './text.js';
import qrcode from 'qrcode-generator';
import { parseShare, shareBase } from '../core/share.js';
export const qrNotice = `qrcode-generator, Copyright (c) 2009 Kazuhiko Arase
MIT License

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.`;
export function draw(canvas, r, en, link = false) {
    const w = 1200, h = r.share_code ? 1032 : 858;
    canvas.width = w * 1.5;
    canvas.height = h * 1.5;
    const c = canvas.getContext('2d');
    c.scale(1.5, 1.5);
    const ink = '#eff9fd', mid = '#a2b9c6', sub = '#7a99ab', mint = '#62efd0', blue = '#87bcff', teal = '#154846', bg = '#091827';
    function box(x, y, w, h, color, radius = 0) {
        c.fillStyle = color;
        c.beginPath();
        c.roundRect(x, y, w, h, radius);
        c.fill();
    }
    function text(v, x, y, size, color = ink, bold = 500, max = 1090, right = false) {
        c.fillStyle = color;
        c.textAlign = right ? 'right' : 'left';
        c.font = bold + ' ' + size + 'px "Inter","Segoe UI","Microsoft YaHei","Noto Sans CJK SC",sans-serif';
        c.fillText(v, x, y, max);
    }
    const t = (cn, us) => (en ? us : cn);
    const a = r.rounds[0], v = r.median;
    box(0, 0, w, h, bg);
    for (let i = 0; i < 3; i++)
        box(56 + i * 11, 51 - i * 6, 7, 16 + i * 6, mint, 3);
    text('FastLLM Hub', 100, 66, 28, ink, 700);
    text('v' + r.hub + '   /   ' + r.os, 300, 65, 20, mid);
    text(t('本地自测  ·  未经独立认证', 'LOCAL TEST  ·  UNVERIFIED') + '    /    ' + r.date, 1142, 64, 19, mid, 600, 600, true);
    const model = r.model + (r.quant && !r.model.includes(r.quant) ? ' · ' + r.quant : '');
    text(model, 54, 143, 48, ink, 700);
    text(hardware(r), 56, 188, 26, mid, 500);
    text(describe(r, en), 56, 226, 22, mid);
    box(56, 264, 1088, 220, '#112939', 22);
    text(t('单路生成  /  第 2–4 轮中位数', 'DECODE  /  MEDIAN OF ROUNDS 2–4'), 84, 313, 21, mint, 600, 415);
    text(fmt(v.decode), 80, 410, 90, ink, 700, 300);
    text('tok/s', 411, 406, 26, mid);
    text('TTFT  ' + fmt(v.ttft, 2) + ' ms     ·     ' + t('命中 ', 'Hit ') + fmt(v.hit * 100) + '%', 86, 453, 21, mid);
    const peak = Math.max(...r.rounds.map((s) => s.decode));
    r.rounds.forEach((q, i) => {
        const y = 305 + i * 45;
        text('0' + (i + 1), 579, y + 7, 18, mid, 600);
        box(620, y - 9, 366, 17, '#213f51', 6);
        box(620, y - 9, Math.max(2, (366 * q.decode) / peak), 17, i ? mint : blue, 6);
        text(fmt(q.decode), 1106, y + 7, 20, i ? ink : blue, 600, 110, true);
    });
    text(t('第 1 轮', 'ROUND 1'), 58, 545, 21, blue, 700);
    text('Prefill ≈ ' + fmt(a.prefill) + ' tok/s', 266, 545, 24, ink, 600);
    text('TTFT   ' + fmt(a.ttft, 2) + ' ms', 625, 545, 24, ink, 600);
    text(t('命中 ', 'Hit ') + a.cached + ' / ' + a.prompt, 1140, 545, 22, mid, 600, 230, true);
    box(56, 580, 1088, 1, '#254151');
    text(t('输入 / 轮', 'INPUT / ROUND'), 58, 627, 19, sub, 600);
    text(t('输出  ·  共四轮', 'OUTPUT  ·  FOUR ROUNDS'), 365, 627, 19, sub, 600);
    text(t('前缀缓存', 'PREFIX CACHE'), 880, 627, 19, sub, 600);
    text(a.prompt + ' tokens', 56, 673, 29, ink, 600);
    text(r.rounds.map((v) => v.tokens).join('   /   '), 363, 673, 29, ink, 600);
    text(r.config.prefix == null ? '—' : r.config.prefix ? 'ON' : 'OFF', 879, 673, 29, ink, 600);
    text(t('内置固定输入 · 单路串行 · 温度 0 · 输出上限 128 · Prefill 按未命中输入 / TTFT 估算', 'Built-in prompt · 1 stream · T=0 · max 128 · Prefill estimated as uncached tokens / TTFT'), 58, 735, 20, mid);
    box(56, 767, 1088, 1, teal);
    text('fastllm.com.cn', 56, 822, 29, mint, 700);
    const shared = r.share_code && parseShare(r.share_code);
    if (!shared) {
        text('FASTLLM   /   BENCHMARK   01', 1144, 820, 18, mid, 600, 590, true);
        return;
    }
    const url = shareBase + shared.code;
    const online = link && !!parseShare(url);
    text(online
        ? t('扫码查看配置与安装指南', 'Scan for setup and installation')
        : t('扫码获取配置码', 'Scan for the configuration code'), 56, 882, 32, ink, 700, 830);
    text(t('FastLLM Hub  /  模型库  /  导入配置码', 'FastLLM Hub  /  Model library  /  Import configuration code'), 56, 925, 22, mid, 500, 830);
    text([
        shared.engineBuild && 'v' + shared.engineBuild.version + ' · ' + shared.engineBuild.source.slice(0, 8),
        r.revision ? 'Model · ' + r.revision.slice(0, 12) : t('权重版本未核对', 'Weights unverified'),
    ]
        .filter(Boolean)
        .join('   /   '), 880, 820, 18, mid, 500, 500, true);
    c.save();
    c.font = '600 22px "Cascadia Mono",Consolas,monospace';
    c.textAlign = 'left';
    c.fillStyle = mint;
    const code = shared.code;
    if (code.length > 64) {
        const cut = Math.ceil(code.length / 2);
        c.font = '600 18px "Cascadia Mono",Consolas,monospace';
        c.fillText(code.slice(0, cut), 56, 965, 830);
        c.fillText(code.slice(cut), 56, 994, 830);
    }
    else
        c.fillText(code, 56, 986, 830);
    c.restore();
    const qr = qrcode(0, 'M');
    qr.addData(online ? url : code, 'Byte');
    qr.make();
    const count = qr.getModuleCount();
    // Use whole backing pixels and leave a quiet zone of at least four modules.
    c.save();
    c.resetTransform();
    const step = Math.floor(330 / (count + 8));
    const pad = Math.floor((330 - count * step) / 2);
    c.fillStyle = '#fff';
    c.fillRect(1386, 1182, 330, 330);
    c.fillStyle = '#091827';
    for (let y = 0; y < count; y++)
        for (let x = 0; x < count; x++)
            if (qr.isDark(y, x))
                c.fillRect(1386 + pad + x * step, 1182 + pad + y * step, step, step);
    c.restore();
}
