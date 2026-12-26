import { advance, endpoint, feedLimit, submissionLimit, trust, verifySnapshot, } from './community.js';
const cache = 'fastllm.bench.feed.v1.' + trust;
async function request(path, signal, body) {
    const res = await fetch(endpoint + path, {
        method: body ? 'POST' : 'GET',
        credentials: 'omit',
        referrerPolicy: 'no-referrer',
        cache: 'no-store',
        redirect: 'error',
        signal,
        body,
        headers: body ? { 'Content-Type': 'application/json' } : {},
    });
    const max = body ? 1024 : feedLimit;
    if (!res.ok || !res.body || Number(res.headers.get('Content-Length')) > max) {
        await res.body?.cancel();
        throw Error(!res.ok ? '服务暂不可用 (HTTP ' + res.status + ')' : '响应大小异常');
    }
    const reader = res.body.getReader();
    const decoder = new TextDecoder('utf8', { fatal: true });
    let raw = '', received = 0;
    try {
        for (;;) {
            const { done, value } = await reader.read();
            if (done)
                return raw + decoder.decode();
            if ((received += value.length) > max)
                throw Error('响应过大');
            raw += decoder.decode(value, { stream: true });
        }
    }
    finally {
        await reader.cancel().catch(() => { });
    }
}
export async function cached() {
    const raw = localStorage.getItem(cache);
    return raw ? verifySnapshot(raw, trust) : undefined;
}
export async function refresh(signal) {
    const raw = await request('catalog', signal);
    const next = await verifySnapshot(raw, trust);
    return navigator.locks.request(cache, { signal }, async () => {
        const prior = await cached().catch(() => undefined);
        signal.throwIfAborted();
        if (advance(prior, next) === prior)
            return { snapshot: next, changed: false };
        localStorage.setItem(cache, raw);
        return { snapshot: next, changed: true };
    });
}
export async function contribute(data, signal) {
    const body = JSON.stringify(data);
    if (new TextEncoder().encode(body).length > submissionLimit)
        throw Error('投稿过大');
    const receipt = JSON.parse(await request('submissions', signal, body));
    if (!/^[0-9a-f]{24}$/.test(receipt?.id) || !['pending', 'approved', 'rejected'].includes(receipt.status))
        throw Error('投稿回执无效');
    return receipt;
}
