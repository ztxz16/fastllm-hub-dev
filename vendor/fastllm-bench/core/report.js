import { summarizeBench, workload } from './metrics.js';
import { models, shareCode } from './share.js';
export const safe = (s) => typeof s === 'string' && /^[a-zA-Z0-9 ._+(),·-]{1,92}$/.test(s) ? s : null;
// Project only portable fields. Commands are supplied separately by the local UI.
export function makeReport(source, rounds, localCommand) {
    const { model: m, engine: e } = source;
    const p = e.plan;
    if (!p)
        throw Error('缺少启动方案。');
    const command = typeof localCommand === 'string' &&
        /^fastllm-hub serve [a-zA-Z0-9._-]+( --[a-z-]+ [a-zA-Z0-9,._-]+)*$/.test(localCommand) &&
        (!m.local || Object.hasOwn(models, m.id))
        ? localCommand.replace(/ --devices [0-9,]+/g, '')
        : null;
    return {
        schema: 'fastllm.bench.v1',
        site: 'https://fastllm.com.cn',
        date: new Date().toISOString().slice(0, 10),
        self_reported: true,
        weights: m.local ? 'local' : 'catalog',
        workload: workload.id,
        temperature: workload.temperature,
        streams: workload.streams,
        model: m.local
            ? Object.hasOwn(models, m.id)
                ? models[m.id][0]
                : 'Local model'
            : (safe(m.name) ?? safe(m.id) ?? 'Model'),
        engine: safe(m.engine),
        quant: typeof m.quant === 'string' && /^[A-Za-z0-9 /._+-]{1,24}$/.test(m.quant) ? m.quant : null,
        revision: m.managed && m.revision && /^[0-9a-f]{40}$/.test(m.revision) ? m.revision : null,
        hub: safe(source.version),
        os: safe(source.os),
        ram_mib: source.ram ?? null,
        gpus: source.gpus.map((g) => ({
            name: safe(g?.name),
            driver: safe(g?.driver),
            sm: g?.sm ?? null,
            mib: g?.total ?? null,
        })),
        config: {
            gpu_budget_mib: e.options?.gpu_mib || null,
            context: e.context,
            slots: e.concurrency,
            speculative: safe(p.speculative),
            draft: p.draft_tokens,
            mode: safe(p.mode),
            precision: safe(p.precision),
            kv: safe(p.kv),
            memory: safe(p.memory),
            prefix: e.prefix_cache,
            chunk: p.chunk,
            parallel: safe(p.parallel),
        },
        command,
        share_code: shareCode(m, e),
        rounds,
        median: summarizeBench(rounds),
    };
}
