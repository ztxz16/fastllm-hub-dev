import type { Model, Settings, ShareOptions } from './types.js';
export declare const shareBase = "https://fastllm.com.cn/bench/#";
export declare const models: {
    readonly fastq4: readonly ["Qwen4 35B A3B", "NVFP4", "fastq4"];
    readonly 'fastq4-fp8': readonly ["Qwen4 35B A3B", "FP8", "fastq4"];
    readonly fastnano: readonly ["NemoChonk Nano 95B A7B", "MXFP4 / FP8", "fastnano"];
    readonly fastmuse: readonly ["Muse Glimmer 30B", "FP8 Block", "fastmuse"];
    readonly fastdsv41: readonly ["DeepSeek V4.1 Flash", "FP4 / FP8", "fastdsv41"];
};
export declare const settingFields: readonly ("profile" | "speculative" | "threshold" | "prefix_cache" | "offload" | "memory" | "kv" | "precision" | "engram" | "context" | "concurrency" | "chunk" | "draft_tokens" | "gpu_mib" | "host_mib" | "resident" | "threads")[];
export declare function shareCode(m: Model, e: Settings): string | null;
export declare function parseShare(input: string): {
    id: "fastq4" | "fastnano" | "fastdsv41" | "fastmuse" | "fastq4-fp8";
    code: string;
    revision: string | null;
    options: ShareOptions;
    peak: number;
    host: number;
    draft: number;
    mode: string;
    cards: number;
} | null;
export type SharedLaunch = NonNullable<ReturnType<typeof parseShare>>;
export declare function shareSummary(s: SharedLaunch, en?: boolean): string;
