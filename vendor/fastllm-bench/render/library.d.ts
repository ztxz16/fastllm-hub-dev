import { type Catalog, type GPU, type Entry } from '../core/catalog.js';
type Options = {
    node?: GPU[];
    use?: (code: string) => void;
    availability?: (entry: Entry) => {
        issue?: string;
        note?: string;
    };
};
export declare function mountLibrary(host: HTMLElement, data: Catalog, opts?: Options): {
    hardware(gpus: GPU[], availability?: Options["availability"]): void;
    destroy(): void;
};
export {};
