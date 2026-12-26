export const shareBase = 'https://fastllm.com.cn/bench/#';
export const models = {
    fastq4: ['Qwen4 35B A3B', 'NVFP4', 'fastq4'],
    'fastq4-fp8': ['Qwen4 35B A3B', 'FP8', 'fastq4'],
    fastnano: ['NemoChonk Nano 95B A7B', 'MXFP4 / FP8', 'fastnano'],
    fastmuse: ['Muse Glimmer 30B', 'FP8 Block', 'fastmuse'],
    fastdsv41: ['DeepSeek V4.1 Flash', 'FP4 / FP8', 'fastdsv41'],
};
const known = (id) => Object.hasOwn(models, id);
// FLH2 model IDs and FLH1/2 field order are fixed, independent of catalog order.
const modelIds = ['fastq4', 'fastq4-fp8', 'fastnano', 'fastmuse', 'fastdsv41'];
const choices = {
    profile: ['auto', 'chat', 'agent', 'api', 'long'],
    speculative: ['off', 'mtp', 'dflash2', 'dspark', 'dflash2-auto'],
    threshold: ['auto', '0', '0.1', '0.2', '0.3', '0.5'],
    prefix_cache: ['off', 'on'],
    offload: ['auto', 'allow', 'deny'],
    memory: ['auto', 'strict', 'pooled'],
    kv: ['auto', 'fp16', 'bf16', 'fp8', 'fp4'],
    precision: ['auto', 'w4a4', 'w4a8', 'fp8'],
    parallel: ['auto', 'tp', 'pp'],
    engram: ['auto', 'mmap', 'cpu'],
};
const limits = {
    context: [2048, 1048576],
    concurrency: [1, 128],
    chunk: [64, 131072],
    draft_tokens: [0, 8],
    gpu_mib: [0, 1048576],
    host_mib: [0, 16777216],
    resident: [0, 1048576],
    threads: [0, 256],
    peak: [0, 1048576],
    host: [0, 16777216],
    hybrid: [0, 1],
};
const keys = Object.keys(choices);
const numbers = Object.keys(limits);
// Keep implicit defaults in the comparison when a key is absent in a decoded launch.
export const settingFields = [
    ...keys.filter((k) => k !== 'parallel'),
    ...numbers.filter((k) => k !== 'peak' && k !== 'host' && k !== 'hybrid'),
];
// Detect transcription errors. The checksum does not establish trust.
function checksum(s) {
    let crc = -1;
    for (let i = 0; i < s.length; i++) {
        crc ^= s.charCodeAt(i);
        for (let b = 0; b < 8; b++)
            crc = (crc >>> 1) ^ (crc & 1 ? 0xedb88320 : 0);
    }
    return ~crc >>> 0;
}
// Treat the launch fields as mixed-radix digits, preserving the entire optional
// 20-byte weight revision. Base58 excludes 0/O and I/l for manual transcription.
const alphabet = '123456789ABCDEFGHJKLMNPQRSTUVWXYZabcdefghijkmnopqrstuvwxyz';
function base58(n) {
    let token = '';
    do {
        token = alphabet[Number(n % 58n)] + token;
        n /= 58n;
    } while (n);
    return token;
}
const checkDigits = (token) => base58(BigInt(checksum(token))).padStart(6, '1');
const radices = [
    ...keys.map((k) => choices[k].length),
    ...numbers.map((k) => limits[k][1] + 1),
    modelIds.length,
];
function compact(id, values, revision) {
    let packed = revision === 'local' ? 0n : BigInt('0x' + revision) + 1n;
    const fields = [...values, modelIds.indexOf(id)];
    for (const [i, value] of fields.entries()) {
        if (value < 0 || value >= radices[i])
            return null;
        packed = packed * BigInt(radices[i]) + BigInt(value);
    }
    const token = base58(packed);
    return 'FLH2-' + token + checkDigits(token);
}
function unpack(code) {
    if (code.startsWith('FLH2-')) {
        const token = code.slice(5, -6);
        if (!token || token.length > 72 || token.startsWith('1') || checkDigits(token) !== code.slice(-6))
            return null;
        let packed = 0n;
        for (const c of token) {
            const digit = alphabet.indexOf(c);
            if (digit < 0)
                return null;
            packed = packed * 58n + BigInt(digit);
        }
        const fields = new Array(radices.length);
        for (let i = radices.length - 1; i >= 0; i--) {
            const radix = BigInt(radices[i]);
            fields[i] = Number(packed % radix);
            packed /= radix;
        }
        if (packed > 1n << 160n)
            return null;
        const id = modelIds[fields.pop()];
        const revision = packed ? (packed - 1n).toString(16).padStart(40, '0') : 'local';
        return { id, values: fields, revision };
    }
    if (!/^FLH1-[a-z0-9-]+(?:\.[a-z0-9]+)+$/.test(code))
        return null;
    const [first, ...fields] = code.split('.');
    const id = first.slice(5);
    if (!known(id) || fields.pop() !== checksum(code.slice(0, code.lastIndexOf('.'))).toString(36))
        return null;
    const revision = fields.pop();
    if (!revision || !/^(local|[0-9a-f]{40})$/.test(revision) || fields.length !== keys.length + numbers.length)
        return null;
    const values = fields.map((n) => parseInt(n, 36));
    if (values.some((n, i) => !Number.isSafeInteger(n) || n.toString(36) !== fields[i]))
        return null;
    return { id, values, revision };
}
export function shareCode(m, e) {
    const p = e.plan, o = e.options;
    if (!p ||
        !known(m.id) ||
        m.engine !== models[m.id][2] ||
        typeof e.prefix_cache !== 'boolean' ||
        (m.quant !== models[m.id][1] && !(m.local && m.quant === 'Safetensors')) ||
        !['gpu', 'hybrid'].includes(p.mode) ||
        !['single', 'tp', 'pp'].includes(p.parallel))
        return null;
    const revision = m.managed && m.revision && /^[a-f0-9]{40}$/.test(m.revision) ? m.revision : 'local';
    const muse = m.id === 'fastmuse' && p.speculative === 'dflash2';
    if (muse && (o?.draft_tokens == null || (o.draft_tokens !== 0 && o.draft_tokens !== p.draft_tokens)))
        return null;
    const flags = {
        profile: o?.profile ?? 'auto',
        speculative: muse && !o?.draft_tokens ? 'dflash2-auto' : p.speculative,
        threshold: p.threshold ?? 'auto',
        prefix_cache: e.prefix_cache ? 'on' : 'off',
        offload: o?.offload ?? 'auto',
        memory: p.memory === 'native' ? 'auto' : p.memory,
        kv: p.kv === 'native' ? 'auto' : p.kv,
        precision: p.precision === 'native' ? 'auto' : p.precision,
        parallel: p.parallel === 'single' ? 'auto' : p.parallel,
        engram: o?.engram ?? 'auto',
    };
    const values = {
        context: e.context,
        concurrency: e.concurrency,
        chunk: p.chunk,
        draft_tokens: p.draft_tokens,
        gpu_mib: o?.gpu_mib ?? 0,
        host_mib: o?.host_mib ?? 0,
        resident: p.resident ?? 0,
        threads: o?.threads ?? 0,
        peak: p.estimate_mib?.peak ?? 0,
        host: p.estimate_mib?.host ?? 0,
        hybrid: Number(p.mode === 'hybrid'),
    };
    const fields = [
        ...keys.map((k) => choices[k].indexOf(flags[k])),
        ...numbers.map((k) => values[k]),
    ];
    if (!fields.every((n) => Number.isSafeInteger(n)))
        return null;
    const code = compact(m.id, fields, revision);
    return code && parseShare(code) ? code : null;
}
export function parseShare(input) {
    if (typeof input !== 'string' || input.length > 256)
        return null;
    const raw = input.trim();
    const code = raw.startsWith(shareBase) ? raw.slice(shareBase.length) : raw;
    const decoded = unpack(code);
    if (!decoded)
        return null;
    const { id, values, revision } = decoded;
    const options = { engine: models[id][2] };
    let dynamicMuse = false;
    for (const [i, k] of keys.entries()) {
        const v = choices[k][values[i]];
        if (v === undefined)
            return null;
        if (v === 'dflash2-auto') {
            if (id !== 'fastmuse')
                return null;
            dynamicMuse = true;
            options.speculative = 'dflash2';
        }
        else if (v !== 'auto')
            Object.assign(options, { [k]: v });
    }
    const amounts = {};
    for (const [i, k] of numbers.entries()) {
        const n = values[keys.length + i], [min, max] = limits[k];
        if (n < min || n > max)
            return null;
        amounts[k] = n;
    }
    const { peak, host, hybrid, ...params } = amounts;
    if (params.resident > params.context ||
        (options.speculative === 'off' ? params.draft_tokens || options.threshold : !params.draft_tokens))
        return null;
    Object.assign(options, params);
    if (dynamicMuse)
        options.draft_tokens = 0;
    return {
        id,
        code,
        revision: revision === 'local' ? null : revision,
        options,
        peak,
        host,
        draft: params.draft_tokens,
        mode: hybrid ? 'hybrid' : 'gpu',
        cards: options.parallel ? 2 : 1,
    };
}
export function shareSummary(s, en = false) {
    const o = s.options;
    return [
        o.engine,
        en ? s.mode : s.mode === 'hybrid' ? '混推' : '全显存',
        o.parallel?.toUpperCase() ?? (en ? '1 GPU' : '单卡'),
        (en ? 'CTX ' : '上下文 ') + o.context,
        (en ? 'Slots ' : '并发 ') + o.concurrency,
        o.memory === 'strict' && !en ? '严格模式' : o.memory,
        o.precision?.toUpperCase(),
        'KV ' + (o.kv ?? 'auto'),
        en ? 'Prefix ' + o.prefix_cache : o.prefix_cache === 'on' ? '前缀缓存开启' : '前缀缓存关闭',
        s.draft
            ? o.speculative?.toUpperCase() +
                (o.draft_tokens
                    ? ' ×' + s.draft + (s.id === 'fastmuse' ? '' : (en ? ' @ ' : ' 阈值 ') + (o.threshold ?? 'auto'))
                    : ' auto:' + s.draft)
            : en
                ? 'Draft off'
                : '无推测',
        (en ? 'Chunk ' : '分块 ') + o.chunk,
        o.gpu_mib && 'GPU ' + o.gpu_mib + ' MiB',
        o.host_mib && 'RAM ' + o.host_mib + ' MiB',
        o.profile,
        o.engram && 'Engram ' + o.engram,
        o.threads && o.threads + (en ? ' threads' : ' 线程'),
        o.resident && 'Resident ' + o.resident,
        o.offload && 'Offload ' + o.offload,
    ]
        .filter(Boolean)
        .join(' · ');
}
