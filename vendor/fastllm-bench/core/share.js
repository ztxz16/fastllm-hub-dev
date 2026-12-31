export const shareBase = 'https://fastllm.com.cn/bench/#';
export const models = {
    fastq4: ['Qwen4 35B A3B', 'NVFP4', 'fastq4'],
    'fastq4-fp8': ['Qwen4 35B A3B', 'FP8', 'fastq4'],
    fastnano: ['NemoChonk Nano 95B A7B', 'MXFP4 / FP8', 'fastnano'],
    fastmuse: ['Muse Glimmer 30B', 'FP8 Block', 'fastmuse'],
    fastdsv41: ['DeepSeek V4.1 Flash', 'FP4 / FP8', 'fastdsv41'],
    'fastq4-bf16': ['Qwen4 35B A3B', 'BF16', 'fastq4'],
    fasthy4flash: ['Tencent Hy4.1 Flash', 'INT4', 'fasthy4flash'],
    'hy4.1-flash-nvfp4': ['Tencent Hy4.1 Flash', 'NVFP4', 'fasthy4flash'],
    'hy4.1-flash-bf16': ['Tencent Hy4.1 Flash', 'BF16', 'fasthy4flash'],
    'hy4.1-flash-q4_k_m': ['Tencent Hy4.1 Flash', 'GGUF Q4_K_M', 'fasthy4flash'],
    'hy4.1-flash-q3_k': ['Tencent Hy4.1 Flash', 'GGUF Q3_K', 'fasthy4flash'],
    'hy4.1-flash-iq2_xxs': ['Tencent Hy4.1 Flash', 'GGUF GSQ-RCO IQ2_XXS', 'fasthy4flash'],
    'hy4.1-flash-iq2_s': ['Tencent Hy4.1 Flash', 'GGUF GSQ-RCO IQ2_S', 'fasthy4flash'],
    'hy4.1-flash-q2_k_xl': ['Tencent Hy4.1 Flash', 'GGUF GSQ-RCO Q2_K_XL', 'fasthy4flash'],
    'hy4.1-flash-q3_k_s': ['Tencent Hy4.1 Flash', 'GGUF GSQ-RCO Q3_K_S', 'fasthy4flash'],
    'muse-1.5-fp8': ['Muse Glimmer 1.5 30B', 'FP8 Block', 'fastmuse'],
    'muse-1.5-int4': ['Muse Glimmer 1.5 30B', 'INT4', 'fastmuse'],
    'muse-1.5-nvfp4': ['Muse Glimmer 1.5 30B', 'NVFP4', 'fastmuse'],
    'muse-1.5-gguf-q4_k_m': ['Muse Glimmer 1.5 30B', 'GGUF Q4_K_M', 'fastmuse'],
    'muse-1.5-gguf-q8_0': ['Muse Glimmer 1.5 30B', 'GGUF Q8_0', 'fastmuse'],
    'muse-1.5-gguf-bf16': ['Muse Glimmer 1.5 30B', 'GGUF BF16', 'fastmuse'],
    'muse-1.5-ista-iq2_s': ['Muse Glimmer 1.5 30B', 'GGUF GSQ-RCO ISTA IQ2_S', 'fastmuse'],
    'muse-1.5-ista-iq2_xs': ['Muse Glimmer 1.5 30B', 'GGUF GSQ-RCO ISTA IQ2_XS', 'fastmuse'],
    'muse-1.5-ista-iq3_s': ['Muse Glimmer 1.5 30B', 'GGUF GSQ-RCO ISTA IQ3_S', 'fastmuse'],
    'muse-1.5-ista-iq3_xxs': ['Muse Glimmer 1.5 30B', 'GGUF GSQ-RCO ISTA IQ3_XXS', 'fastmuse'],
    'muse-1.5-xylolabs-iq2_xs': ['Muse Glimmer 1.5 30B', 'GGUF GSQ-RCO Xylolabs IQ2_XS', 'fastmuse'],
    'muse-1.5-xylolabs-iq2_xxs': ['Muse Glimmer 1.5 30B', 'GGUF GSQ-RCO Xylolabs IQ2_XXS', 'fastmuse'],
    'muse-1.5-xylolabs-iq3_xxs': ['Muse Glimmer 1.5 30B', 'GGUF GSQ-RCO Xylolabs IQ3_XXS', 'fastmuse'],
    'muse-1.5-xylolabs-q3_k_xl': ['Muse Glimmer 1.5 30B', 'GGUF GSQ-RCO Xylolabs Q3_K_XL', 'fastmuse'],
    'qwen4-gguf-q4_k_m': ['Qwen4 35B A3B', 'GGUF Q4_K_M', 'fastq4'],
    'qwen4-gguf-q8_0': ['Qwen4 35B A3B', 'GGUF Q8_0', 'fastq4'],
    'qwen4-gguf-q2_k': ['Qwen4 35B A3B', 'GGUF Q2_K', 'fastq4'],
    'qwen4-gguf-q4_k': ['Qwen4 35B A3B', 'GGUF Q4_K', 'fastq4'],
    'qwen4-gsq-iq3_xxs': ['Qwen4 35B A3B', 'GGUF GSQ-RCO IQ3_XXS', 'fastq4'],
    'qwen4-gsq-iq2_s': ['Qwen4 35B A3B', 'GGUF GSQ-RCO IQ2_S', 'fastq4'],
    'qwen4-gsq-iq3_s': ['Qwen4 35B A3B', 'GGUF GSQ-RCO IQ3_S', 'fastq4'],
    'qwen4-gsq-q2_k_xl': ['Qwen4 35B A3B', 'GGUF GSQ-RCO Q2_K_XL', 'fastq4'],
    'qwen4-gsq-q3_k': ['Qwen4 35B A3B', 'GGUF GSQ-RCO Q3_K', 'fastq4'],
    'qwen4-gsq-q3_k_xl': ['Qwen4 35B A3B', 'GGUF GSQ-RCO Q3_K_XL', 'fastq4'],
    'qwen4-gsq-q3_k_xxs': ['Qwen4 35B A3B', 'GGUF GSQ-RCO Q3_K_XXS', 'fastq4'],
    'qwen4-gsq-q4_k_s': ['Qwen4 35B A3B', 'GGUF GSQ-RCO Q4_K_S', 'fastq4'],
    'qwen4-ud-q2_k_xl': ['Qwen4 35B A3B', 'GGUF UD-Q2_K_XL', 'fastq4'],
    'qwen4-ud-q3_k_xl': ['Qwen4 35B A3B', 'GGUF UD-Q3_K_XL', 'fastq4'],
    'qwen4-ud-q4_k_xl': ['Qwen4 35B A3B', 'GGUF UD-Q4_K_XL', 'fastq4'],
    'deepseek-1214-ud-q3_k_xl': ['DeepSeek V4.1 Flash 1214', 'GGUF UD-Q3_K_XL', 'fastdsv41'],
    'deepseek-1214-ud-iq3_xxs': ['DeepSeek V4.1 Flash 1214', 'GGUF UD-IQ3_XXS', 'fastdsv41'],
    'deepseek-1214-ud-iq3_s': ['DeepSeek V4.1 Flash 1214', 'GGUF UD-IQ3_S', 'fastdsv41'],
    'deepseek-1214-ud-iq2_xxs': ['DeepSeek V4.1 Flash 1214', 'GGUF UD-IQ2_XXS', 'fastdsv41'],
    'deepseek-1214-ud-q2_k_xl': ['DeepSeek V4.1 Flash 1214', 'GGUF UD-Q2_K_XL', 'fastdsv41'],
    'deepseek-1214-ud-q4_k_xl': ['DeepSeek V4.1 Flash 1214', 'GGUF UD-Q4_K_XL', 'fastdsv41'],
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
const extended = {
    ...choices,
    speculative: [...choices.speculative, 'dfly'],
    precision: [...choices.precision, 'bf16', 'a8'],
    vision: ['auto', 'off', 'on'],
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
const extendedKeys = Object.keys(extended);
const numbers = Object.keys(limits);
// Keep implicit defaults in the comparison when a key is absent in a decoded launch.
export const settingFields = [
    ...extendedKeys.filter((k) => k !== 'parallel'),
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
// FLH3 has a fixed model digit so adding models never changes existing codes.
const registry = new Map(Object.keys(models).map((id) => [checksum(id), id]));
if (registry.size !== Object.keys(models).length)
    throw Error('Duplicate model identifier');
const extendedRadices = [
    ...extendedKeys.map((k) => extended[k].length),
    ...numbers.map((k) => limits[k][1] + 1),
    2 ** 32,
];
const git = /^[0-9a-f]{40}$/;
const versionTag = /^[0-9]{1,6}\.[0-9]{1,6}\.[0-9]{1,6}(?:-[a-zA-Z0-9.-]{1,16})?$/;
export function weightRevision(m, e) {
    const rev = e.build && 'model_revision' in e.build ? e.build.model_revision : m.revision;
    return m.managed && typeof rev === 'string' && git.test(rev) ? rev : null;
}
function compact(id, values, revision, v3, build, draft) {
    let packed = revision === 'local' ? 0n : BigInt('0x' + revision) + 1n;
    const bases = v3 ? extendedRadices : radices;
    if (build)
        packed = (packed << 160n) | BigInt('0x' + build.source);
    if (draft)
        packed = (packed << 160n) | BigInt('0x' + draft);
    const fields = [...values, v3 ? checksum(id) : modelIds.indexOf(id)];
    for (const [i, value] of fields.entries()) {
        if (value < 0 || value >= bases[i])
            return null;
        packed = packed * BigInt(bases[i]) + BigInt(value);
    }
    const token = base58(packed);
    if (!v3)
        return 'FLH2-' + token + checkDigits(token);
    const body = 'FLH3-' + (build?.version ?? '') + '~' + (draft ? 'd' : 'n') + token;
    return body + checkDigits(body);
}
function unpack(code) {
    const v3 = code.startsWith('FLH3-');
    if (v3 || code.startsWith('FLH2-')) {
        const bases = v3 ? extendedRadices : radices;
        const body = code.slice(0, -6);
        const split = v3 ? body.indexOf('~') : 4;
        const version = body.slice(5, split);
        if (v3 && (split < 5 || (version && !versionTag.test(version)) || !/^[dn]$/.test(body[split + 1] ?? '')))
            return null;
        const token = body.slice(split + (v3 ? 2 : 1));
        if (!token ||
            token.length > (v3 ? 138 : 72) ||
            token.startsWith('1') ||
            checkDigits(v3 ? body : token) !== code.slice(-6))
            return null;
        let packed = 0n;
        for (const c of token) {
            const digit = alphabet.indexOf(c);
            if (digit < 0)
                return null;
            packed = packed * 58n + BigInt(digit);
        }
        const fields = new Array(bases.length);
        for (let i = bases.length - 1; i >= 0; i--) {
            const radix = BigInt(bases[i]);
            fields[i] = Number(packed % radix);
            packed /= radix;
        }
        function popHash() {
            const hex = BigInt.asUintN(160, packed).toString(16).padStart(40, '0');
            packed >>= 160n;
            return hex;
        }
        const draftRevision = v3 && body[split + 1] === 'd' ? popHash() : null;
        const engineBuild = version ? { version, source: popHash() } : null;
        if (packed > 1n << 160n)
            return null;
        const index = fields.pop();
        const id = v3 ? registry.get(index) : modelIds[index];
        if (!id)
            return null;
        const revision = packed ? (packed - 1n).toString(16).padStart(40, '0') : 'local';
        return { id, values: fields, revision, engineBuild, draftRevision, v3 };
    }
    if (!/^FLH1-[a-z0-9-]+(?:\.[a-z0-9]+)+$/.test(code))
        return null;
    const [first, ...fields] = code.split('.');
    const id = first.slice(5);
    if (!known(id) ||
        !modelIds.includes(id) ||
        fields.pop() !== checksum(code.slice(0, code.lastIndexOf('.'))).toString(36))
        return null;
    const revision = fields.pop();
    if (!revision || !/^(local|[0-9a-f]{40})$/.test(revision) || fields.length !== keys.length + numbers.length)
        return null;
    const values = fields.map((n) => parseInt(n, 36));
    if (values.some((n, i) => !Number.isSafeInteger(n) || n.toString(36) !== fields[i]))
        return null;
    return { id, values, revision, v3: false, engineBuild: null, draftRevision: null };
}
export function shareCode(m, e) {
    const p = e.plan, o = e.options;
    if (!p ||
        !known(m.id) ||
        m.engine !== models[m.id][2] ||
        typeof e.prefix_cache !== 'boolean' ||
        m.quant !== models[m.id][1] ||
        !['gpu', 'hybrid'].includes(p.mode) ||
        !['single', 'tp', 'pp'].includes(p.parallel))
        return null;
    const revision = weightRevision(m, e) ?? 'local';
    const b = e.build?.engine;
    const build = b &&
        typeof b.version === 'string' &&
        versionTag.test(b.version) &&
        typeof b.source === 'string' &&
        git.test(b.source)
        ? b
        : null;
    const d = e.build?.draft_revision;
    const draft = ['dflash2', 'dspark'].includes(p.speculative) && typeof d === 'string' && git.test(d) ? d : null;
    const muse = m.engine === 'fastmuse' && p.speculative === 'dflash2';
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
        engram: p.engram ?? o?.engram ?? 'auto',
        vision: o?.vision ?? 'auto',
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
    const v3 = !!(build ||
        draft ||
        !modelIds.includes(m.id) ||
        flags.vision !== 'auto' ||
        !choices.speculative.some((v) => v === flags.speculative) ||
        !choices.precision.some((v) => v === flags.precision));
    const fields = [
        ...(v3 ? extendedKeys : keys).map((k) => extended[k].indexOf(flags[k])),
        ...numbers.map((k) => values[k]),
    ];
    if (!fields.every((n) => Number.isSafeInteger(n)))
        return null;
    const code = compact(m.id, fields, revision, v3, build, draft);
    return code && parseShare(code) ? code : null;
}
export function parseShare(input) {
    if (typeof input !== 'string' || input.length > 256)
        return null;
    const raw = input.trim().replace(/\r?\n/g, '');
    const code = raw.startsWith(shareBase) ? raw.slice(shareBase.length) : raw;
    const decoded = unpack(code);
    if (!decoded)
        return null;
    const { id, values, revision, engineBuild, draftRevision, v3 } = decoded;
    const fields = v3 ? extendedKeys : keys;
    const options = { engine: models[id][2] };
    let dynamicMuse = false;
    for (const [i, k] of fields.entries()) {
        const v = extended[k][values[i]];
        if (!v3 && values[i] >= choices[k].length)
            return null;
        if (v === undefined)
            return null;
        if (v === 'dflash2-auto') {
            if (models[id][2] !== 'fastmuse')
                return null;
            dynamicMuse = true;
            options.speculative = 'dflash2';
        }
        else if (v !== 'auto')
            Object.assign(options, { [k]: v });
    }
    const amounts = {};
    for (const [i, k] of numbers.entries()) {
        const n = values[fields.length + i], [min, max] = limits[k];
        if (n < min || n > max)
            return null;
        amounts[k] = n;
    }
    const { peak, host, hybrid, ...params } = amounts;
    if (params.resident > params.context ||
        (options.vision === 'on' &&
            (params.concurrency !== 1 || options.prefix_cache !== 'off' || options.speculative !== 'off')) ||
        (options.speculative === 'dfly' &&
            (options.engine !== 'fasthy4flash' ||
                params.concurrency !== 1 ||
                params.draft_tokens > 7 ||
                options.parallel === 'pp')) ||
        (['bf16', 'a8'].includes(options.precision ?? '') &&
            (options.engine !== 'fastmuse' || !models[id][1].startsWith('GGUF'))) ||
        (draftRevision && options.speculative !== 'dflash2' && options.speculative !== 'dspark') ||
        (options.speculative === 'off' ? params.draft_tokens || options.threshold : !params.draft_tokens))
        return null;
    Object.assign(options, params);
    if (dynamicMuse)
        options.draft_tokens = 0;
    return {
        id,
        code,
        engineBuild,
        draftRevision,
        revision: revision === 'local' ? null : revision,
        options,
        peak,
        host,
        draft: params.draft_tokens,
        mode: hybrid ? 'hybrid' : 'gpu',
        cards: options.parallel ? 2 : 1,
    };
}
export function precisionLabel(s) {
    const quant = models[s.id][1];
    const compute = s.options.precision?.toUpperCase();
    if (!compute || compute === 'AUTO' || compute === quant.toUpperCase())
        return quant;
    return quant + ' · ' + compute;
}
export function draftLabel(s, en = false) {
    const o = s.options;
    if (!s.draft)
        return en ? 'Draft off' : '无推测';
    const method = o.speculative === 'dflash2' ? 'DFlash2' : o.speculative === 'dfly' ? 'DFly' : o.speculative?.toUpperCase();
    if (o.engine === 'fastmuse' ? !!o.draft_tokens : o.threshold === '0')
        return method + (en ? ' fixed × ' : ' 固定 × ') + s.draft;
    if (o.threshold && o.threshold !== 'auto')
        return method + (en ? ' threshold ' : ' 阈值 ') + o.threshold + ' ≤ ' + s.draft;
    return method + (en ? ' auto ≤ ' : ' 动态 ≤ ') + s.draft;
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
        draftLabel(s, en),
        (en ? 'Chunk ' : '分块 ') + o.chunk,
        o.gpu_mib && 'GPU ' + o.gpu_mib + ' MiB',
        o.host_mib && 'RAM ' + o.host_mib + ' MiB',
        o.profile,
        o.vision && (en ? 'Vision ' : '视觉 ') + o.vision,
        o.engram && 'Engram ' + o.engram,
        o.threads && o.threads + (en ? ' threads' : ' 线程'),
        o.resident && 'Resident ' + o.resident,
        o.offload && 'Offload ' + o.offload,
    ]
        .filter(Boolean)
        .join(' · ');
}
