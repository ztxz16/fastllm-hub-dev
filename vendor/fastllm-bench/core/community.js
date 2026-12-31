import { aggregate, catalog, configKey, fromReport, match, readCatalog, } from './catalog.js';
import { workload } from './metrics.js';
// The transport never carries a user-selected URL, raw capture, executable or command line.
export const endpoint = 'https://fastllm.com.cn/bench/api/v1/';
export const trust = 'f3e2dcc1ad771922c3a190a7a3c2f278b5f7925ae479e14ba24d16a309a03163';
export const feedLimit = 4 * 1024 * 1024;
export const submissionLimit = 8192;
export const domain = 'fastllm.bench.snapshot.v1';
export const submissionSchema = 'fastllm.bench.submission.v1';
export function submission(report) {
    const r = fromReport(report);
    const run = { ...r, origin: 'community' };
    return { schema: submissionSchema, workload: workload.id, run: catalog([run]).runs[0] };
}
function canonical(v) {
    if (!v || typeof v !== 'object')
        return JSON.stringify(v);
    if (Array.isArray(v))
        return '[' + v.map(canonical).join(',') + ']';
    const obj = v;
    return ('{' +
        Object.keys(obj)
            .sort()
            .map((k) => JSON.stringify(k) + ':' + canonical(obj[k]))
            .join(',') +
        '}');
}
export function reviewSubmission(value) {
    const v = value;
    const r = catalog([v.run]).runs[0];
    if (r.origin !== 'community' ||
        r.engineBuild !== null ||
        r.runtime !== null ||
        canonical(v) !== canonical({ schema: submissionSchema, workload: workload.id, run: r }))
        throw Error('投稿字段不符合要求');
    return r;
}
export function validatePublished(input) {
    const c = readCatalog(input, false);
    if (!c.runs.length ||
        c.runs.some((r) => r.origin === 'local') ||
        JSON.stringify(c) !== JSON.stringify(input))
        throw Error('配置库不完整、有重复或包含未经审核的字段');
    return c;
}
export async function verifySnapshot(raw, publicKey) {
    if (raw.length > feedLimit || !/^[0-9a-f]{64}$/.test(publicKey))
        throw Error('更新包或信任密钥无效');
    const { body, signature } = JSON.parse(raw);
    if (typeof body !== 'string' || typeof signature !== 'string' || !/^[a-f0-9]{128}$/.test(signature))
        throw Error('缺少配置库签名');
    if (!globalThis.crypto?.subtle)
        throw Error('请使用支持签名验证的 HTTPS 页面或桌面客户端');
    const bytes = (s) => Uint8Array.from(s.match(/../g), (x) => parseInt(x, 16));
    const key = await crypto.subtle.importKey('raw', bytes(publicKey), 'Ed25519', false, ['verify']);
    if (!(await crypto.subtle.verify('Ed25519', key, bytes(signature), new TextEncoder().encode(body))))
        throw Error('配置库签名验证失败');
    const { schema, serial, published, data } = JSON.parse(body);
    if (schema !== domain ||
        !Number.isSafeInteger(serial) ||
        serial < 1 ||
        typeof published !== 'string' ||
        new Date(published).toISOString() !== published)
        throw Error('配置库版本无效');
    return { serial, published, data: validatePublished(data) };
}
export function advance(current, next) {
    if (!current || next.serial > current.serial)
        return next;
    if (next.serial === current.serial && JSON.stringify(current) === JSON.stringify(next))
        return current;
    throw Error('拒绝旧版本或版本号冲突的配置库');
}
function metric(title, unit, base, value, lower = false) {
    const delta = base && value != null ? (value / base - 1) * 100 : null;
    return { title, unit, base, value, delta, lower };
}
export function compare(reference, report) {
    const run = fromReport(report);
    const [actual] = aggregate(catalog([run]));
    const ref = reference.samples[0].run;
    const notes = [];
    if (actual.s.id !== reference.s.id)
        throw Error('测速模型或量化已变化');
    const same = match(actual.gpus, reference.gpus) === 'exact';
    if (!same)
        notes.push('显卡型号、数量或显存不同');
    if (!reference.s.revision || !actual.s.revision)
        notes.push('权重版本未完全记录');
    else if (actual.s.revision !== reference.s.revision)
        notes.push('权重版本不同');
    const omitBuild = { revision: null, engineBuild: null, draftRevision: null };
    if (configKey({ ...actual.s, ...omitBuild }) !== configKey({ ...reference.s, ...omitBuild }))
        notes.push('启动参数不同');
    if (run.driver !== ref.driver)
        notes.push('驱动版本不同');
    if (run.hub !== ref.hub)
        notes.push('Hub 版本不同');
    const a = actual.s.engineBuild;
    const b = reference.s.engineBuild;
    if (a && b) {
        if (a.version !== b.version || a.source !== b.source)
            notes.push('引擎构建不同');
    }
    else if (!run.engineBuild || !ref.engineBuild)
        notes.push('引擎版本未核对');
    else if (run.engineBuild !== ref.engineBuild)
        notes.push('引擎构建不同');
    if (!run.runtime || !ref.runtime)
        notes.push('Runtime 版本未核对');
    else if (run.runtime !== ref.runtime)
        notes.push('Runtime 版本不同');
    if (reference.s.mode === 'hybrid')
        notes.push('混推还受主机性能影响');
    if (reference.s.options.speculative === 'dflash2' || reference.s.draftRevision || actual.s.draftRevision) {
        if (!reference.s.draftRevision || !actual.s.draftRevision)
            notes.push('草稿权重版本未核对');
        else if (actual.s.draftRevision !== reference.s.draftRevision)
            notes.push('草稿权重版本不同');
    }
    if (reference.origin === 'local')
        notes.push('参考值来自本地导入');
    const lengths = (r) => JSON.stringify(r.timings.map(([prompt, cached, tokens]) => [prompt, cached, tokens]));
    if (lengths(run) !== lengths(ref))
        notes.push('实际输入、缓存或输出长度不同');
    return {
        notes,
        actual,
        metrics: [
            metric('生成', 'tok/s', reference.decode, actual.decode),
            metric('首字', 'ms', reference.ttft, actual.ttft, true),
            metric('首轮预填充 ≈', 'tok/s', reference.prefill, actual.prefill),
            metric('缓存命中', '%', reference.hit * 100, actual.hit * 100),
        ],
    };
}
