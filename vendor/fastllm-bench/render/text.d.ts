import type { BenchReport } from '../core/report.js';
export declare const fmt: (n: number | null, d?: number) => string;
export declare function hardware(r: BenchReport): string;
export declare function describe(r: BenchReport, en: boolean): string;
export declare function markdown(r: BenchReport, en: boolean): string;
