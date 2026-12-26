import { type submission } from './community.js';
export declare function cached(): Promise<import("./community.js").Snapshot | undefined>;
export declare function refresh(signal: AbortSignal): Promise<{
    snapshot: import("./community.js").Snapshot;
    changed: boolean;
}>;
export declare function contribute(data: ReturnType<typeof submission>, signal: AbortSignal): Promise<{
    id: string;
    status: "pending" | "approved" | "rejected";
}>;
