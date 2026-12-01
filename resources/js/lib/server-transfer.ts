/** Statuses a transfer goes through while it is running. */
export type ActiveServerTransferStatus =
    | 'archiving'
    | 'transferring'
    | 'extracting'
    | 'completing';

/** Every status a `server_transfers` row can hold. */
export type ServerTransferStatus =
    | ActiveServerTransferStatus
    | 'completed'
    | 'failed'
    | 'cancelled';

/** Deleting the server from the node it left, once the transfer completed. */
export type ServerTransferSourceCleanup =
    | 'pending'
    | 'retrying'
    | 'removed'
    | 'kept';

/** Admin view of a transfer (`admin.servers.transfer.show`). */
export type ServerTransferSnapshot = {
    id: number;
    status: ServerTransferStatus;
    is_active: boolean;
    progress: number;
    bytes_done: number | null;
    bytes_total: number | null;
    bytes_per_second: number | null;
    error: string | null;
    source_cleanup: ServerTransferSourceCleanup | null;
    source_cleanup_error: string | null;
    source_node: string | null;
    target_node: string | null;
    started_at: string | null;
    updated_at: string | null;
};

/** What a locked client server page shows (`serverTransfer` shared prop). */
export type ServerTransferLock = {
    status: ActiveServerTransferStatus;
    progress: number;
};

/** Same-origin JSON GET used by the transfer polling loops. */
export async function fetchTransferJson<T>(
    url: string,
    signal?: AbortSignal,
): Promise<T> {
    const response = await fetch(url, {
        credentials: 'same-origin',
        headers: {
            Accept: 'application/json',
            'X-Requested-With': 'XMLHttpRequest',
        },
        signal,
    });

    if (!response.ok) {
        throw new Error(`HTTP ${response.status}`);
    }

    return (await response.json()) as T;
}

export function clampProgress(progress: number): number {
    return Math.min(100, Math.max(0, progress));
}
