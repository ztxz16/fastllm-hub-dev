export const workload = {
    id: 'builtin-128-v1',
    streams: 1,
    temperature: 0,
    maxTokens: 128,
    rounds: 4,
};
function median(xs) {
    if (xs.length !== workload.rounds - 1 || xs.some((n) => n == null || !Number.isFinite(n)))
        return null;
    return xs.map(Number).sort((a, b) => a - b)[1];
}
const valid = (v) => v != null && Number.isSafeInteger(v) && v >= 0;
export function measure(a) {
    const { tokens, first_us, last_us, prompt, cached } = a;
    if (a.done !== true ||
        a.error ||
        !['stop', 'length', 'eos'].includes(a.finish) ||
        !valid(tokens) ||
        tokens < 2 ||
        tokens > workload.maxTokens ||
        !valid(prompt) ||
        !prompt ||
        !valid(cached) ||
        cached > prompt ||
        !valid(first_us) ||
        !first_us ||
        !valid(last_us) ||
        last_us <= first_us)
        throw Error('这轮缺少有效时序或输入计数，请重新测试。');
    return {
        prompt,
        cached,
        tokens,
        first_us,
        last_us,
        ttft: first_us / 1000,
        decode: ((tokens - 1) * 1e6) / (last_us - first_us),
        prefill: prompt === cached ? null : ((prompt - cached) * 1e6) / first_us,
    };
}
export function summarizeBench(rounds) {
    const warm = rounds.slice(1);
    if (rounds.length !== workload.rounds || rounds.some((v) => v.prompt !== rounds[0].prompt))
        throw Error('四轮的输入需一致。');
    return {
        ttft: median(warm.map((r) => r.ttft)),
        decode: median(warm.map((r) => r.decode)),
        prefill: median(warm.map((r) => r.prefill)),
        hit: warm.reduce((n, r) => n + r.cached, 0) / rounds[0].prompt / warm.length,
    };
}
