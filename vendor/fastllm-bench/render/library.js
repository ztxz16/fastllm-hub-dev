import { aggregate, catalog, hardwareLabel, hardwareSet, readCatalog, search, } from '../core/catalog.js';
import { shareBase } from '../core/share.js';
function el(tag, text = '', cls = '') {
    const item = document.createElement(tag);
    if (text)
        item.textContent = text;
    if (cls)
        item.className = cls;
    return item;
}
function action(title, run, cls = '') {
    const b = el('button', title, cls);
    b.type = 'button';
    b.onclick = run;
    return b;
}
const tokenLabel = (n) => (n % 1024 === 0 ? n / 1024 + 'K' : String(n));
const short = (v) => v?.slice(0, 10) || '未知';
const size = (n) => (n / 1024).toFixed(1) + ' GiB';
const num = (v) => v.toFixed(1);
const optionsFor = (a) => [...new Map(a.map(([key, text]) => [key, text])).entries()];
export function mountLibrary(host, data, opts = {}) {
    const root = el('div', '', 'fb-library');
    let saved = data;
    let entries = aggregate(saved);
    let node = opts.node ?? [];
    let check = opts.availability;
    let limit = 12;
    let dead = false;
    let exactOnly = node.length > 0 && search(entries, { exact: true }, node).length > 0;
    const intro = el('div', '', 'fb-intro');
    const subtitle = el('div');
    const stat = el('strong');
    const machine = el('div');
    const toggle = action('', () => {
        exactOnly = !exactOnly;
        if (exactOnly)
            gpu.value = '';
        refresh();
    }, 'fb-alt');
    subtitle.append(stat, machine);
    intro.append(subtitle, toggle);
    const controls = el('div', '', 'fb-filters');
    const input = el('input');
    input.type = 'search';
    input.placeholder = '搜索显卡、模型或推测方式';
    input.setAttribute('aria-label', '搜索显卡、模型或推测方式');
    input.oninput = refresh;
    controls.append(input);
    function select(title, values) {
        const field = el('select');
        field.setAttribute('aria-label', title);
        field.onchange = refresh;
        field.add(new Option(title, ''));
        for (const [key, name] of values)
            field.add(new Option(name, key));
        controls.append(field);
        return field;
    }
    const gpu = select('全部显卡', []);
    gpu.onchange = () => {
        exactOnly = false;
        refresh();
    };
    const model = select('全部模型', []);
    const mode = select('部署方式', [
        ['gpu', '全显存'],
        ['hybrid', 'CPU 混推'],
    ]);
    const context = select('上下文下限', [4, 8, 16, 32, 64, 128, 256].map((n) => [String(n * 1024), '至少 ' + n + 'K']));
    const draft = select('推测解码', [
        ['off', '无推测'],
        ['mtp', 'MTP'],
        ['dflash2', 'DFlash2'],
        ['dspark', 'DSpark'],
    ]);
    const sort = select('生成速度优先', [
        ['ttft', '首字延迟优先'],
        ['date', '最近测试优先'],
    ]);
    function choices() {
        for (const [field, pairs] of [
            [gpu, optionsFor(entries.map((e) => [hardwareSet(e.gpus), e.gpu]))],
            [model, optionsFor(entries.map((e) => [e.s.id, e.name + ' · ' + e.quant]))],
        ]) {
            const old = field.value;
            field.options.length = 1;
            for (const [key, name] of pairs)
                field.add(new Option(name, key));
            field.value = pairs.some(([k]) => k === old) ? old : '';
        }
    }
    function refresh() {
        limit = 12;
        render();
    }
    const list = el('div', '', 'fb-list');
    const bar = el('div', '', 'fb-toolbar');
    const count = el('span');
    const note = el('p', '', 'fb-note');
    note.setAttribute('role', 'status');
    const file = el('input');
    file.type = 'file';
    file.hidden = true;
    file.multiple = true;
    file.accept = '.json,application/json';
    file.onchange = async () => {
        const files = Array.from(file.files ?? []);
        file.value = '';
        if (!files.length)
            return;
        try {
            if (files.length > 64 || files.reduce((n, f) => n + f.size, 0) > 4 * 1024 * 1024)
                throw Error('一次最多导入 64 个文件，合计不超过 4 MiB');
            const loaded = await Promise.all(files.map(async (f) => {
                const bytes = await f.arrayBuffer();
                const raw = new TextDecoder(new Uint8Array(bytes)[0] === 255 ? 'utf-16le' : 'utf-8').decode(bytes);
                return readCatalog(JSON.parse(raw)).runs;
            }));
            if (dead)
                return;
            const before = saved.runs.length;
            if (before + loaded.flat().length > 10000)
                throw Error('记录数超出上限');
            saved = catalog([...saved.runs, ...loaded.flat()]);
            entries = aggregate(saved);
            choices();
            clear();
            note.textContent =
                '本次新增 ' + (saved.runs.length - before) + ' 条本地实测，重复记录已忽略。关闭页面后清除。';
        }
        catch {
            note.textContent =
                '未导入。请检查文件大小、配置码、设备和四轮记录。支持测速 JSON 或 Bench 索引，最多 64 份、合计 4 MiB。';
        }
    };
    function clear() {
        input.value = '';
        for (const s of [gpu, model, mode, context, draft, sort])
            s.value = '';
        exactOnly = false;
        refresh();
    }
    bar.append(count, action('重置筛选', clear), action('导入本地报告', () => file.click()), file);
    const hint = el('p', '单流短输入 · 每轮最多输出 128 token · 后三轮取中位数。不同模型、上下文或缓存状态的速度仅供参考。', 'fb-note');
    root.append(intro, controls, bar, note, list, hint);
    host.replaceChildren(root);
    function render() {
        const q = {
            text: input.value,
            gpu: gpu.value,
            model: model.value,
            mode: mode.value,
            context: Number(context.value),
            speculative: draft.value,
            sort: (sort.value || 'decode'),
            exact: exactOnly,
        };
        const rows = search(entries, q, node).map((e) => ({ ...e, availability: check?.(e) }));
        if (check)
            rows.sort((a, b) => Number(!!a.availability?.issue) - Number(!!b.availability?.issue));
        const picks = new Set();
        const exactCount = node.length ? search(entries, { exact: true }, node).length : 0;
        stat.textContent = opts.use
            ? node.length
                ? '当前节点 · ' + hardwareLabel(node)
                : '未识别节点显卡'
            : '社区实测 · ' + saved.runs.length + ' 次';
        machine.textContent = node.length
            ? exactCount
                ? '同型号、卡数和显存的配置有 ' + exactCount + ' 组'
                : '没有同卡记录。以下为其他显卡实测，仅供参考。'
            : opts.use
                ? '可手动选择显卡，运行前将在当前节点重新检查。'
                : '选择显卡与模型，查看实测数据和可导入的启动配置。';
        toggle.hidden = !node.length;
        toggle.textContent = exactOnly ? '查看全部显卡' : '只看同卡';
        toggle.setAttribute('aria-pressed', String(exactOnly));
        count.textContent =
            rows.length + ' 组配置 · ' + rows.reduce((n, v) => n + v.samples.length, 0) + ' 次实测';
        list.replaceChildren();
        if (!rows.length) {
            const empty = el('div', '', 'fb-empty');
            empty.append(el('strong', '没有符合条件的实测'), el('div', '试试减少筛选条件，或导入本机测速 JSON。'), action('查看全部配置', clear, 'fb-alt'));
            list.append(empty);
        }
        for (const e of rows.slice(0, limit)) {
            const row = el('article', '', 'fb-card');
            const head = el('div', '', 'fb-line');
            const s = e.s;
            const title = el('h3', e.name + ' · ' + e.quant);
            const flag = el('span', e.fit === 'exact'
                ? '同卡实测'
                : e.fit === 'similar'
                    ? '相同 SM · 参考'
                    : e.fit === 'other'
                        ? '其他显卡'
                        : e.gpu, 'fb-badge');
            if (e.fit === 'exact')
                flag.classList.add('fb-hit');
            head.append(title, flag);
            const settings = el('div', '', 'fb-settings');
            const spec = s.draft
                ? s.options.speculative?.toUpperCase() + ' ' + (s.options.draft_tokens ? '×' : '动态 ≤') + s.draft
                : '无推测';
            settings.textContent = [
                node.length ? e.gpu : null,
                s.mode === 'gpu' ? '全显存' : 'CPU 混推',
                tokenLabel(s.options.context) + ' 上下文',
                spec,
                'KV ' + (s.options.kv ?? '自动').toUpperCase(),
                s.options.gpu_mib ? '预算 ' + size(s.options.gpu_mib) : null,
            ]
                .filter(Boolean)
                .join(' · ');
            const rates = el('div', '', 'fb-rates');
            for (const [label, value, unit, mark] of [
                ['生成', num(e.decode), 'tok/s', e.fastest ? '同组最快' : ''],
                ['首字', e.ttft.toFixed(2), 'ms', e.quickest ? '同组最低' : ''],
                ['首轮预填充 ≈', e.prefill === null ? '—' : num(e.prefill), 'tok/s', ''],
                ['缓存命中', num(e.hit * 100), '%', ''],
            ]) {
                const cell = el('div');
                cell.append(el('span', label), el('b', value), el('small', unit));
                if (mark)
                    cell.append(el('em', mark));
                rates.append(cell);
            }
            const bottom = el('div', '', 'fb-line');
            const r = e.samples[0].run;
            const source = {
                acceptance: '验收实测',
                local: '本地导入',
                community: '社区投稿 · 已审核',
                capture: 'Hub 自测',
            }[r.origin];
            const sourceText = source +
                ' · ' +
                (e.samples.length === 1
                    ? '单次样本'
                    : e.samples.length + ' 次 · ' + num(e.low) + '–' + num(e.high) + ' tok/s') +
                ' · ' +
                e.date;
            const detail = el('details');
            const summary = el('summary', '参数与记录');
            const info = el('div', '', 'fb-record');
            const recorded = e.samples[0].rows;
            info.append(el('div', e.detail), el('div', e.gpus.map((g) => g.name + ' / SM' + g.sm + ' / ' + g.mib + ' MiB').join(' + ') +
                ' · 驱动 ' +
                (r.driver ?? '未知')), el('div', '实测单流 · 输入 ' +
                recorded[0].prompt +
                ' · 各轮输出 ' +
                recorded.map((v) => v.tokens).join(' / ') +
                ' · 首轮命中 ' +
                recorded[0].cached), el('div', '权重 ' +
                short(s.revision) +
                ' · 引擎 ' +
                short(r.engineBuild) +
                ' · Runtime ' +
                short(r.runtime) +
                ' · Hub ' +
                short(r.hub)), el('div', s.peak
                ? '每卡显存估算 ' + size(s.peak) + ' · 主存估算 ' + size(s.host)
                : '未记录显存估算，请在 Hub 检查启动方案。'));
            if (!e.comparable)
                info.append(el('div', '版本或运行条件不足以严格比较，仅供参数复用。'));
            if (s.mode === 'hybrid')
                info.append(el('div', '混推速度还取决于 CPU、内存和存储。显存预算是测试限制，不是物理显存。'));
            for (const v of e.samples)
                info.append(el('div', v.run.date + ' · ' + v.decode.toFixed(2) + ' tok/s · ' + v.ttft.toFixed(2) + ' ms'));
            const field = el('input');
            field.readOnly = true;
            field.setAttribute('aria-label', '配置码');
            field.value = s.code;
            field.onclick = () => field.select();
            info.append(field);
            detail.append(summary, info);
            const actions = el('div', '', 'fb-actions');
            function copy(text) {
                void (async () => {
                    try {
                        await navigator.clipboard.writeText(text);
                        note.textContent = '已复制，可在 Hub 的「模型库 → 导入配置码」中使用。';
                    }
                    catch {
                        detail.open = true;
                        field.value = text;
                        field.focus();
                        field.select();
                        note.textContent = '已选中，请手动复制。';
                    }
                })();
            }
            actions.append(action('复制配置码', () => copy(s.code)));
            if (opts.use)
                actions.append(action(e.availability?.issue ? '检查方案' : '使用配置', () => opts.use(s.code, e), 'fb-primary'));
            else if (opts.review)
                actions.append(action('查看配置', () => opts.review(s.code), 'fb-primary'));
            else
                actions.append(action('复制复现链接', () => copy(shareBase + s.code), 'fb-primary'));
            bottom.append(el('span', sourceText), actions);
            row.append(head, settings, rates);
            const status = e.availability;
            if (status) {
                const pick = e.fit === 'exact' && !status.issue && e.origin !== 'local' && !picks.has(s.id) && q.sort !== 'date';
                if (pick)
                    picks.add(s.id);
                const fit = el('div', '', 'fb-fit');
                if (pick)
                    fit.append(el('strong', q.sort === 'ttft' ? '同卡参考 · 首字优先　' : '同卡参考 · 生成优先　'));
                fit.append(status.issue || status.note || '');
                row.append(fit);
            }
            row.append(bottom, detail);
            list.append(row);
        }
        if (rows.length > limit)
            list.append(action('加载更多', () => {
                limit += 12;
                render();
            }, 'fb-alt'));
    }
    choices();
    render();
    return {
        update(next) {
            saved = catalog([...next.runs, ...saved.runs.filter((r) => r.origin === 'local')]);
            entries = aggregate(saved);
            choices();
            if (!search(entries, { exact: true }, node).length)
                exactOnly = false;
            refresh();
        },
        hardware(gpus, availability) {
            const hadNode = node.length > 0;
            node = gpus;
            check = availability;
            if (!node.length || !search(entries, { exact: true }, node).length)
                exactOnly = false;
            else if (!hadNode && !gpu.value && !input.value)
                exactOnly = search(entries, { exact: true }, node).length > 0;
            render();
        },
        destroy() {
            dead = true;
            root.remove();
        },
    };
}
