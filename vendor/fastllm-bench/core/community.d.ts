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
            id: "fastq4" | "fastnano" | "fastdsv41" | "fastmuse" | "fasthy4flash" | "fastq4-fp8" | "fastq4-bf16" | "hy4.1-flash-nvfp4" | "hy4.1-flash-bf16" | "hy4.1-flash-q4_k_m" | "hy4.1-flash-q3_k" | "hy4.1-flash-iq2_xxs" | "hy4.1-flash-iq2_s" | "hy4.1-flash-q2_k_xl" | "hy4.1-flash-q3_k_s" | "muse-1.5-fp8" | "muse-1.5-int4" | "muse-1.5-nvfp4" | "muse-1.5-gguf-q4_k_m" | "muse-1.5-gguf-q8_0" | "muse-1.5-gguf-bf16" | "muse-1.5-ista-iq2_s" | "muse-1.5-ista-iq2_xs" | "muse-1.5-ista-iq3_s" | "muse-1.5-ista-iq3_xxs" | "muse-1.5-xylolabs-iq2_xs" | "muse-1.5-xylolabs-iq2_xxs" | "muse-1.5-xylolabs-iq3_xxs" | "muse-1.5-xylolabs-q3_k_xl" | "qwen4-gguf-q4_k_m" | "qwen4-gguf-q8_0" | "qwen4-gguf-q2_k" | "qwen4-gguf-q4_k" | "qwen4-gsq-iq3_xxs" | "qwen4-gsq-iq2_s" | "qwen4-gsq-iq3_s" | "qwen4-gsq-q2_k_xl" | "qwen4-gsq-q3_k" | "qwen4-gsq-q3_k_xl" | "qwen4-gsq-q3_k_xxs" | "qwen4-gsq-q4_k_s" | "qwen4-ud-q2_k_xl" | "qwen4-ud-q3_k_xl" | "qwen4-ud-q4_k_xl" | "deepseek-1214-ud-q3_k_xl" | "deepseek-1214-ud-iq3_xxs" | "deepseek-1214-ud-iq3_s" | "deepseek-1214-ud-iq2_xxs" | "deepseek-1214-ud-q2_k_xl" | "deepseek-1214-ud-q4_k_xl";
            code: string;
            engineBuild: {
                version: string;
                source: string;
            } | null;
            draftRevision: string | null;
            revision: string | null;
            options: import("./types.js").ShareOptions;
            peak: number;
            host: number;
            draft: number;
            mode: string;
            cards: number;
        };
        name: "Qwen4 35B A3B" | "NemoChonk Nano 95B A7B" | "Muse Glimmer 30B" | "DeepSeek V4.1 Flash" | "Tencent Hy4.1 Flash" | "Muse Glimmer 1.5 30B" | "DeepSeek V4.1 Flash 1214";
        quant: "NVFP4" | "FP8" | "MXFP4 / FP8" | "FP8 Block" | "FP4 / FP8" | "BF16" | "INT4" | "GGUF Q4_K_M" | "GGUF Q3_K" | "GGUF GSQ-RCO IQ2_XXS" | "GGUF GSQ-RCO IQ2_S" | "GGUF GSQ-RCO Q2_K_XL" | "GGUF GSQ-RCO Q3_K_S" | "GGUF Q8_0" | "GGUF BF16" | "GGUF GSQ-RCO ISTA IQ2_S" | "GGUF GSQ-RCO ISTA IQ2_XS" | "GGUF GSQ-RCO ISTA IQ3_S" | "GGUF GSQ-RCO ISTA IQ3_XXS" | "GGUF GSQ-RCO Xylolabs IQ2_XS" | "GGUF GSQ-RCO Xylolabs IQ2_XXS" | "GGUF GSQ-RCO Xylolabs IQ3_XXS" | "GGUF GSQ-RCO Xylolabs Q3_K_XL" | "GGUF Q2_K" | "GGUF Q4_K" | "GGUF GSQ-RCO IQ3_XXS" | "GGUF GSQ-RCO IQ3_S" | "GGUF GSQ-RCO Q3_K" | "GGUF GSQ-RCO Q3_K_XL" | "GGUF GSQ-RCO Q3_K_XXS" | "GGUF GSQ-RCO Q4_K_S" | "GGUF UD-Q2_K_XL" | "GGUF UD-Q3_K_XL" | "GGUF UD-Q4_K_XL" | "GGUF UD-IQ3_XXS" | "GGUF UD-IQ3_S" | "GGUF UD-IQ2_XXS";
        engine: "fastq4" | "fastnano" | "fastdsv41" | "fastmuse" | "fasthy4flash";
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
