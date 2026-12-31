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
/** The artwork is local. A failed decode still produces a readable, scannable report. */
export async function loadArtwork(url) {
    const image = new Image();
    image.src = url;
    try {
        await image.decode();
        return image;
    }
    catch {
        return null;
    }
}
const paper = '#060d11';
const ice = '#f1fbfc';
const mint = '#65f7d5';
const muted = '#a4b9c1';
const hairline = '#284048';
const face = '"Inter","Segoe UI","Microsoft YaHei","Noto Sans CJK SC",sans-serif';
function drawQR(c, value, left, top, size) {
    const qr = qrcode(0, 'M');
    qr.addData(value, 'Byte');
    qr.make();
    // Keep every module pixel-aligned in the exported image, including after scaling the artwork.
    c.save();
    const scale = c.getTransform().a;
    c.resetTransform();
    const count = qr.getModuleCount();
    const width = Math.round(size * scale);
    const step = Math.floor(width / (count + 8));
    const pad = Math.floor((width - count * step) / 2);
    const x = Math.round(left * scale), y = Math.round(top * scale);
    c.fillStyle = '#fff';
    c.beginPath();
    c.roundRect(x, y, width, width, 12 * scale);
    c.fill();
    c.fillStyle = '#020909';
    for (let j = 0; j < count; j++)
        for (let i = 0; i < count; i++)
            if (qr.isDark(j, i))
                c.fillRect(x + pad + i * step, y + pad + j * step, step, step);
    c.restore();
}
export function draw(canvas, r, en, link = false, art) {
    const shared = r.share_code ? parseShare(r.share_code) : null;
    const online = link && shared && parseShare(shareBase + shared.code);
    const width = 1200, height = shared ? 1380 : 1080;
    canvas.width = width * 1.5;
    canvas.height = height * 1.5;
    const c = canvas.getContext('2d');
    c.scale(1.5, 1.5);
    const t = (cn, us) => (en ? us : cn);
    const first = r.rounds[0], warm = r.median;
    function box(x, y, w, h, fill) {
        c.fillStyle = fill;
        c.fillRect(x, y, w, h);
    }
    function text(value, x, y, size, fill = ice, weight = 500, max = 1080, right = false) {
        c.fillStyle = fill;
        c.textAlign = right ? 'right' : 'left';
        c.font = weight + ' ' + size + 'px ' + face;
        const measured = c.measureText(value).width;
        if (measured > max)
            c.font = weight + ' ' + Math.max(size * 0.76, (size * max) / measured) + 'px ' + face;
        c.fillText(value, x, y, max);
    }
    box(0, 0, width, height, paper);
    if (art)
        c.drawImage(art, 0, 0, width, 600);
    const fade = c.createLinearGradient(0, 0, 0, 600);
    fade.addColorStop(0, '#020709ed');
    fade.addColorStop(0.12, '#0207098c');
    fade.addColorStop(0.26, '#04101600');
    fade.addColorStop(0.7, '#04101500');
    fade.addColorStop(1, paper);
    box(0, 0, width, 600, fade);
    const shade = c.createLinearGradient(0, 0, 790, 0);
    shade.addColorStop(0, '#040b10de');
    shade.addColorStop(0.6, '#060c1196');
    shade.addColorStop(0.85, '#040a1044');
    shade.addColorStop(1, '#040a1000');
    box(0, 0, width, 600, shade);
    // Hub's three stacked layers, drawn at print resolution.
    c.save();
    c.translate(52, 34);
    c.scale(0.12, 0.12);
    c.fillStyle = mint;
    c.fill(new Path2D('M77 167 254 70l181 97-181 96Z'));
    c.fillStyle = '#3dbda8';
    c.fill(new Path2D('M77 255l51-28 126 68 129-68 52 28-181 96Z'));
    c.fillStyle = '#d4ffef';
    c.fill(new Path2D('M77 344l51-28 126 68 129-68 52 28-181 96Z'));
    c.restore();
    text('FastLLM Hub', 123, 78, 37, ice, 750);
    text(t('本地自测', 'LOCAL TEST') + '    /    ' + r.date, 1140, 73, 23, '#d3e0e5', 600, 470, true);
    // Keep the measured number and unit together, including on very fast devices.
    c.save();
    c.translate(68, 184);
    c.transform(1, 0, -0.28, 1, 0, 0);
    for (let i = 0; i < 3; i++)
        box(i * 14, 0, 9, 24, [mint, '#40baa7', '#24695e'][i]);
    c.restore();
    text(t('单路生成   /   DECODE', 'DECODE   /   SINGLE STREAM'), 122, 207, 28, mint, 700, 450);
    const number = fmt(warm.decode);
    c.save();
    c.translate(43, 402);
    c.transform(1, 0, -0.15, 1, 0, 0);
    c.font = '900 238px "Arial Black","Segoe UI",Arial,sans-serif';
    c.textAlign = 'left';
    const digits = c.measureText(number);
    const scale = Math.min(1, 566 / digits.width);
    const metal = c.createLinearGradient(0, -175, 0, 5);
    metal.addColorStop(0, '#ffffff');
    metal.addColorStop(0.6, '#eefffc');
    metal.addColorStop(1, '#78f3dd');
    c.fillStyle = metal;
    c.scale(scale, 1);
    c.shadowColor = '#001216';
    c.shadowBlur = 18;
    c.fillText(number, 0, 0);
    c.restore();
    c.save();
    c.shadowColor = '#000';
    c.shadowBlur = 9;
    text('tok/s', 56 + scale * digits.width, 399, 45, mint, 700);
    c.restore();
    text(t('第 2–4 轮中位数', 'MEDIAN OF ROUNDS 2–4'), 62, 458, 25, '#c7d9dc', 550);
    const suffix = ' · ' + r.quant;
    const name = r.quant && r.model.endsWith(suffix) ? r.model.slice(0, -suffix.length) : r.model;
    text(name, 58, 575, 64, ice, 750);
    text([r.quant, hardware(r)].filter(Boolean).join('   /   '), 61, 626, 29, '#c1d3d9', 600);
    const prefix = r.config.prefix == null ? '—' : r.config.prefix ? 'ON' : 'OFF';
    text(describe(r, en) + ' · ' + t('前缀缓存 ', 'Prefix ') + prefix, 61, 667, 24, muted);
    box(60, 701, 1080, 1, hairline);
    function value(x, label, v, unit, max) {
        text(label, x, 754, 24, muted, 550, max);
        text(v, x - 2, 824, 61, ice, 750, max - 90);
        const w = Math.min(max - 90, c.measureText(v).width);
        if (v !== '—')
            text(unit, x + w + 12, 822, 25, mint, 650, 78);
    }
    value(60, t('首轮预填充 ≈', 'PREFILL  /  R1 ≈'), fmt(first.prefill), 'tok/s', 371);
    value(476, t('首字延迟 · 后三轮', 'TTFT  /  R2–4'), fmt(warm.ttft, 2), 'ms', 326);
    value(849, t('缓存命中 · 后三轮', 'CACHE HIT  /  R2–4'), fmt(warm.hit * 100), '%', 290);
    for (const x of [429, 802])
        box(x, 741, 1, 86, hairline);
    text(t('四轮生成速度', 'DECODE BY ROUND') + '  ·  tok/s', 60, 894, 22, muted, 600, 285);
    r.rounds.forEach((q, i) => {
        const x = 385 + i * 195;
        text('0' + (i + 1), x, 894, 21, mint, 700, 40);
        text(fmt(q.decode), x + 48, 895, 29, ice, 700, 122);
    });
    const outputs = r.rounds.map((v) => v.tokens);
    const tokens = outputs.every((n) => n === first.tokens) ? first.tokens + ' × 4' : outputs.join(' / ');
    text(t('首轮命中 ', 'R1 cache ') +
        first.cached +
        ' / ' +
        first.prompt +
        ' tokens    ·    TTFT ' +
        fmt(first.ttft, 2) +
        ' ms    ·    ' +
        t('输出 ', 'Output ') +
        tokens +
        ' tokens    ·    T = 0', 60, 953, 23, muted);
    box(60, 994, 1080, 1, hairline);
    if (!shared) {
        text('fastllm.com.cn', 60, 1053, 27, mint, 700, 300);
        text('Hub v' + (r.hub || '—') + '   /   ' + (r.os || '—') + '   /   ' + t('未经独立认证', 'UNVERIFIED'), 1140, 1051, 22, muted, 500, 725, true);
        return;
    }
    text(online ? t('扫码查看配置', 'Scan for setup') : t('扫码获取配置码', 'Scan for the code'), 59, 1080, 46, ice, 750, 717);
    text(online
        ? t('在电脑上打开链接，或把原图粘贴到 Hub 模型库', 'Open on your PC or paste this card into the Hub library')
        : t('在 Hub 模型库中直接粘贴原图或配置码', 'Paste the card or code into the Hub model library'), 60, 1131, 25, '#c1d5d9', 500, 725);
    text('fastllm.com.cn', 60, 1193, 35, mint, 700);
    const versions = [
        'Hub v' + (r.hub || '—'),
        r.os,
        shared.engineBuild &&
            'Engine v' + shared.engineBuild.version + ' · ' + shared.engineBuild.source.slice(0, 8),
        r.revision ? 'Model · ' + r.revision.slice(0, 12) : t('权重版本未核对', 'Weights unverified'),
    ].filter(Boolean);
    text(versions.join('   /   '), 60, 1243, 20, muted, 500, 718);
    const code = shared.code;
    const lineCount = Math.min(4, Math.ceil(code.length / 62));
    const lineSize = Math.ceil(code.length / lineCount);
    c.font = '500 19px "Cascadia Mono",Consolas,monospace';
    c.fillStyle = '#9cb5bc';
    for (let i = 0; i < lineCount; i++)
        c.fillText(code.slice(i * lineSize, (i + 1) * lineSize), 61, 1284 + 24 * i, 722);
    drawQR(c, online ? shareBase + code : code, 826, 1028, 314);
}
