import { makeReport, safe } from './report.js';
import { measure, workload } from './metrics.js';
import { models, parseShare } from './share.js';
function checkedCode(value, report) {
    const s = parseShare(value);
    const c = report.config;
    if (!s ||
        s.options.engine !== report.engine ||
        s.revision !== report.revision ||
        s.options.context !== c.context ||
        s.options.concurrency !== c.slots ||
        s.mode !== c.mode ||
        s.options.speculative !== c.speculative ||
        s.draft !== c.draft ||
        s.options.chunk !== c.chunk ||
        s.options.prefix_cache !== (c.prefix ? 'on' : 'off') ||
        (s.options.parallel ?? 'single') !== c.parallel ||
        (s.options.gpu_mib || null) !== c.gpu_budget_mib ||
        ['precision', 'kv', 'memory'].some((k) => (s.options[k] ?? 'auto') !== (c[k] === 'native' ? 'auto' : c[k])) ||
        (report.quant !== models[s.id][1] && report.quant !== 'Safetensors'))
        throw Error('分享码和报告的配置不一致。');
    return s.code;
}
function validate(source, stamp) {
    const { engine: e, model: m, gpus } = source;
    const values = [
        e?.context,
        e?.concurrency,
        e?.plan?.draft_tokens,
        e?.plan?.chunk,
        e?.options?.gpu_mib,
        source.ram,
        ...gpus.flatMap((g) => [g?.total, g?.sm]),
    ];
    if (typeof stamp !== 'string' ||
        !/^\d{4}-\d{2}-\d{2}$/.test(stamp) ||
        values.some((n) => n != null && (!Number.isSafeInteger(n) || n < 0 || n > 2 ** 40)) ||
        !e?.context ||
        !e.concurrency ||
        !e.plan ||
        (e.prefix_cache != null && typeof e.prefix_cache !== 'boolean') ||
        typeof m?.id !== 'string' ||
        typeof m.quant !== 'string' ||
        !m.quant ||
        typeof m.engine !== 'string' ||
        !m.engine ||
        // Earlier CLI captures use the empty string when local weights are unversioned.
        (m.revision != null &&
            m.revision !== '' &&
            (typeof m.revision !== 'string' || !/^[a-f0-9]{40}$/.test(m.revision))))
        throw Error('报告字段无效。');
}
// Decode the two legacy wire formats without constructing a running Hub instance.
export function parseReport(input) {
    if (!input || typeof input !== 'object' || !('schema' in input))
        throw Error('缺少报告格式。');
    const cli = input.schema === 'fastllm.capture.v1';
    if (!cli && input.schema !== 'fastllm.bench.v1')
        throw Error('不支持的报告格式。');
    const x = input;
    if (!Array.isArray(x.gpus) ||
        x.gpus.length > 16 ||
        !Array.isArray(x.rounds) ||
        x.rounds.length !== workload.rounds)
        throw Error('报告长度无效。');
    if (cli) {
        const capture = x;
        if (!Number.isSafeInteger(capture.timestamp))
            throw Error('采集时间无效。');
        const stamp = new Date(capture.timestamp * 1000).toISOString().slice(0, 10);
        validate(capture, stamp);
        return { ...makeReport(capture, capture.rounds.map(measure)), date: stamp };
    }
    const r = x;
    if ((r.workload != null && r.workload !== workload.id) ||
        (r.streams != null && r.streams !== workload.streams) ||
        (r.temperature != null && r.temperature !== workload.temperature))
        throw Error('不支持的测速负载。');
    const c = r.config;
    if (!c || typeof r.model !== 'string' || !safe(r.model))
        throw Error('无效的模型或启动配置。');
    const source = {
        version: r.hub,
        os: r.os,
        ram: r.ram_mib,
        gpus: r.gpus.map((g) => ({ name: g?.name, driver: g?.driver, sm: g?.sm, total: g?.mib })),
        model: {
            id: 'model',
            name: r.model,
            engine: r.engine ?? '',
            quant: r.quant ?? '',
            managed: !!r.revision,
            revision: r.revision,
        },
        engine: {
            context: c.context,
            concurrency: c.slots,
            prefix_cache: c.prefix,
            options: { gpu_mib: c.gpu_budget_mib ?? undefined },
            plan: {
                chunk: c.chunk,
                draft_tokens: c.draft,
                speculative: c.speculative ?? '',
                mode: c.mode ?? '',
                precision: c.precision ?? '',
                memory: c.memory ?? '',
                kv: c.kv ?? '',
                parallel: c.parallel ?? '',
            },
        },
    };
    validate(source, r.date);
    const rows = r.rounds.map((row) => measure({ ...row, done: true, finish: 'stop' }));
    const result = makeReport(source, rows);
    if (r.share_code != null)
        result.share_code = checkedCode(r.share_code, result);
    result.date = r.date;
    result.weights = r.weights === 'local' ? 'local' : 'catalog';
    return result;
}
