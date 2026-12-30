export type ShareOptions = {
    engine?: 'auto' | 'fastq4' | 'fastnano' | 'fastdsv41' | 'fastmuse' | 'fasthy4flash';
    gpu_mib?: number;
    host_mib?: number;
    profile?: 'auto' | 'chat' | 'agent' | 'api' | 'long';
    context?: number;
    concurrency?: number;
    speculative?: 'auto' | 'off' | 'mtp' | 'dflash2' | 'dspark' | 'dfly';
    threshold?: 'auto' | '0' | '0.1' | '0.2' | '0.3' | '0.5';
    draft_tokens?: number;
    prefix_cache?: 'auto' | 'on' | 'off';
    offload?: 'auto' | 'allow' | 'deny';
    memory?: 'auto' | 'strict' | 'pooled';
    kv?: 'auto' | 'fp16' | 'bf16' | 'fp8' | 'fp4';
    precision?: 'auto' | 'w4a4' | 'w4a8' | 'fp8' | 'bf16' | 'a8';
    vision?: 'auto' | 'off' | 'on';
    parallel?: 'auto' | 'tp' | 'pp';
    engram?: 'auto' | 'mmap' | 'cpu';
    chunk?: number;
    threads?: number;
    resident?: number;
};
export type Model = {
    id: string;
    name?: string;
    engine: string;
    quant: string;
    managed?: boolean;
    local?: boolean;
    revision?: string | null;
};
export type Settings = {
    build?: {
        engine?: {
            version: string;
            source: string;
        } | null;
        model_revision?: string | null;
        draft_revision?: string | null;
    } | null;
    context?: number;
    concurrency?: number;
    prefix_cache?: boolean;
    options?: ShareOptions;
    plan?: {
        chunk: number;
        draft_tokens: number;
        speculative: string;
        threshold?: string;
        precision: string;
        kv: string;
        memory: string;
        parallel: string;
        mode: string;
        engram?: 'cpu' | 'mmap';
        resident?: number;
        estimate_mib?: {
            peak?: number;
            host?: number;
        };
    };
};
export type Timing = {
    done: boolean;
    finish: string;
    tokens: number;
    prompt?: number;
    cached?: number;
    first_us?: number;
    last_us?: number;
    error?: string;
};
export type Device = {
    name?: string | null;
    driver?: string | null;
    sm?: number | null;
    total?: number | null;
};
