import { router } from '@inertiajs/react';
import { useCallback, useEffect, useRef, useState } from 'react';
import { toast } from '@/components/ui/sonner';
import {
    fetchTransferJson,
    type ServerTransferSnapshot,
} from '@/lib/server-transfer';
import { show as showTransferRoute } from '@/routes/admin/servers/transfer';

const POLL_INTERVAL_MS = 1000;

/** Keep polling while the transfer runs or the old node is being cleaned up. */
function needsPolling(transfer: ServerTransferSnapshot | null): boolean {
    return Boolean(
        transfer?.is_active || transfer?.source_cleanup === 'pending',
    );
}

/**
 * Polls the latest transfer of a server while it is running, so the admin
 * sees live progress without reloading the page.
 */
export function useServerTransfer(
    serverId: number,
    initial: ServerTransferSnapshot | null,
) {
    const [transfer, setTransfer] = useState<ServerTransferSnapshot | null>(
        initial,
    );
    const [polling, setPolling] = useState(() => needsPolling(initial));
    const wasActive = useRef(initial?.is_active ?? false);

    const refresh = useCallback(
        async (
            signal?: AbortSignal,
        ): Promise<ServerTransferSnapshot | null> => {
            const data = await fetchTransferJson<{
                transfer: ServerTransferSnapshot | null;
            }>(showTransferRoute.url(serverId), signal);
            setTransfer(data.transfer);

            return data.transfer;
        },
        [serverId],
    );

    useEffect(() => {
        const controller = new AbortController();
        refresh(controller.signal)
            .then((latest) => {
                if (needsPolling(latest)) {
                    setPolling(true);
                }
            })
            .catch(() => undefined);

        return () => controller.abort();
    }, [refresh]);

    useEffect(() => {
        if (!polling) {
            return;
        }

        const controller = new AbortController();
        let timer: number | undefined;
        let stopped = false;

        const tick = async () => {
            try {
                const latest = await refresh(controller.signal);
                if (stopped) {
                    return;
                }
                if (!needsPolling(latest)) {
                    setPolling(false);
                    return;
                }
            } catch {
                if (stopped) {
                    return;
                }
            }
            timer = window.setTimeout(tick, POLL_INTERVAL_MS);
        };

        timer = window.setTimeout(tick, POLL_INTERVAL_MS);

        return () => {
            stopped = true;
            window.clearTimeout(timer);
            controller.abort();
        };
    }, [polling, refresh]);

    useEffect(() => {
        const isActive = transfer?.is_active ?? false;

        if (wasActive.current && !isActive && transfer) {
            if (transfer.status === 'completed') {
                toast.success(
                    `Transfer to ${transfer.target_node ?? 'the target node'} completed.`,
                );
            } else if (transfer.status === 'failed') {
                toast.error(transfer.error ?? 'The transfer failed.');
            }

            router.reload({ only: ['servers', 'allocations'] });
        }

        wasActive.current = isActive;
    }, [transfer]);

    const watch = useCallback(() => {
        refresh()
            .catch(() => undefined)
            .finally(() => setPolling(true));
    }, [refresh]);

    return { transfer, watch };
}
