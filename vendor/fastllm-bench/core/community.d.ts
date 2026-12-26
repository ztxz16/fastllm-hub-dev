import { type Catalog, type Entry, type Run } from './catalog.js';
export declare const endpoint = "https://fastllm.com.cn/bench/api/v1/";
export declare const trust = "f3e2dcc1ad771922c3a190a7a3c2f278b5f7925ae479e14ba24d16a309a03163";
export declare const feedLimit: number;
export declare const submissionLimit = 8192;
export declare const domain = "fastllm.bench.snapshot.v1";
export declare const submissionSchema = "fastllm.bench.submission.v1";
export declare function submission(report: unknown): {
    schema: string;
    workload: "builtin-128-v1";
    run: Run;
};
export declare function reviewSubmission(value: unknown): Run;
export declare function validatePublished(input: unknown): Catalog;
export type Snapshot = {
    serial: number;
    published: string;
    data: Catalog;
};
export declare function verifySnapshot(raw: string, publicKey: string): Promise<Snapshot>;
export declare function advance(current: Snapshot | undefined, next: Snapshot): Snapshot;
export declare function compare(reference: Entry, report: unknown): {
    notes: string[];
    actual: {
        s: {
            id: "fastq4" | "fastnano" | "fastdsv41" | "fastmuse" | "fastq4-fp8";
            code: string;
            revision: string | null;
            options: import("./types.js").ShareOptions;
            peak: number;
            host: number;
            draft: number;
            mode: string;
            cards: number;
        };
        name: "Qwen4 35B A3B" | "NemoChonk Nano 95B A7B" | "Muse Glimmer 30B" | "DeepSeek V4.1 Flash";
        quant: "NVFP4" | "FP8" | "MXFP4 / FP8" | "FP8 Block" | "FP4 / FP8";
        engine: "fastq4" | "fastnano" | "fastdsv41" | "fastmuse";
        samples: {
            run: Run;
            rows: {
                prompt: number;
                cached: number;
                tokens: number;
                first_us: number;
                last_us: number;
                ttft: number;
                decode: number;
                prefill: number | null;
            }[];
            decode: number;
            ttft: number;
            hit: number;
            first: {
                prompt: number;
                cached: number;
                tokens: number;
                first_us: number;
                last_us: number;
                ttft: number;
                decode: number;
                prefill: number | null;
            };
        }[];
        group: string;
        gpus: import("./catalog.js").GPU[];
        date: string;
        origin: "local" | "capture" | "acceptance" | "community";
        gpu: string;
        decode: number;
        low: number;
        high: number;
        ttft: number;
        hit: number;
        prefill: number | null;
        comparable: boolean;
        detail: string;
    };
    metrics: {
        title: string;
        unit: string;
        base: number | null;
        value: number | null;
        delta: number | null;
        lower: boolean;
    }[];
};
