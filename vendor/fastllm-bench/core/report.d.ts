import { type Round } from './metrics.js';
import type { Device, Model, Settings } from './types.js';
export type Source = {
    version?: string | null;
    os?: string | null;
    model: Model;
    engine: Settings;
    ram?: number | null;
    gpus: (Device | null | undefined)[];
};
export declare const safe: (s?: string | null) => string | null;
export declare function makeReport(source: Source, rounds: Round[], localCommand?: string | null): {
    schema: string;
    site: string;
    date: string;
    self_reported: boolean;
    weights: string;
    workload: "builtin-128-v1";
    temperature: 0;
    streams: 1;
    model: string;
    engine: string | null;
    quant: string | null;
    revision: string | null;
    hub: string | null;
    os: string | null;
    ram_mib: number | null;
    gpus: {
        name: string | null;
        driver: string | null;
        sm: number | null;
        mib: number | null;
    }[];
    config: {
        gpu_budget_mib: number | null;
        context: number | undefined;
        slots: number | undefined;
        speculative: string | null;
        draft: number;
        mode: string | null;
        precision: string | null;
        kv: string | null;
        memory: string | null;
        prefix: boolean | undefined;
        chunk: number;
        parallel: string | null;
    };
    command: string | null;
    share_code: string | null;
    rounds: {
        prompt: number;
        cached: number;
        tokens: number;
        first_us: number;
        last_us: number;
        ttft: number;
        decode: number;
        prefill: number | null;
    }[];
    median: {
        ttft: number | null;
        decode: number | null;
        prefill: number | null;
        hit: number;
    };
};
export type BenchReport = ReturnType<typeof makeReport>;
