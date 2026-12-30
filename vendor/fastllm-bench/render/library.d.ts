import { type Catalog, type GPU, type Entry } from '../core/catalog.js';
type Options = {
    node?: GPU[];
    use?: (code: string, entry: Entry) => void;
    review?: (code: string) => void;
    availability?: (entry: Entry) => {
        issue?: string;
        note?: string;
    };
};
export declare function mountLibrary(host: HTMLElement, data: Catalog, opts?: Options): {
    update(next: Catalog): void;
    hardware(gpus: GPU[], availability?: Options["availability"]): void;
    destroy(): void;
};
export {};
