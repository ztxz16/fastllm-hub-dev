import type { Timing } from './types.js';
export declare const workload: {
    readonly id: "builtin-128-v1";
    readonly streams: 1;
    readonly temperature: 0;
    readonly maxTokens: 128;
    readonly rounds: 4;
};
export declare function measure(a: Timing): {
    prompt: number;
    cached: number;
    tokens: number;
    first_us: number;
    last_us: number;
    ttft: number;
    decode: number;
    prefill: number | null;
};
export type Round = ReturnType<typeof measure>;
export declare function summarizeBench(rounds: Round[]): {
    ttft: number | null;
    decode: number | null;
    prefill: number | null;
    hit: number;
};
