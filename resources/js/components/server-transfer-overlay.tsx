import { router, usePage } from '@inertiajs/react';
import { ArrowLeftRight } from 'lucide-react';
import { useEffect, useState } from 'react';
import { ServerTransferProgressBar } from '@/components/server-transfer-progress-bar';
import {
    type ActiveServerTransferStatus,
    clampProgress,
    fetchTransferJson,
    type ServerTransferLock,
} from '@/lib/server-transfer';
import { transfer as transferStatusRoute } from '@/routes/client/servers';

const POLL_INTERVAL_MS = 3000;

const STATUS_LABELS: Record<ActiveServerTransferStatus, string> = {
    archiving: 'Archiving files',
    transferring: 'Moving files',
    extracting: 'Unpacking on the new node',
    completing: 'Finishing up',
};

export function ServerTransferOverlay() {
    const page = usePage();
    const { server, serverTransfer } = page.props as typeof page.props & {
        server?: { id?: number };
        serverTransfer?: ServerTransferLock | null;
    };
    const serverId = server?.id;
    const [transfer, setTransfer] = useState<ServerTransferLock | null>(
        serverTransfer ?? null,
    );

    useEffect(() => {
        setTransfer(serverTransfer ?? null);
    }, [serverTransfer]);

    const active = transfer !== null && serverId !== undefined;

    useEffect(() => {
        if (!active || serverId === undefined) {
            return;
        }

        const controller = new AbortController();
        const timer = window.setInterval(async () => {
            try {
                const data = await fetchTransferJson<{
                    transferring: boolean;
                    transfer: ServerTransferLock | null;
                }>(transferStatusRoute.url(serverId), controller.signal);

                if (data.transferring && data.transfer) {
                    setTransfer(data.transfer);
                    return;
                }

                window.clearInterval(timer);
                setTransfer(null);
                router.reload();
            } catch {
                // Keep the page locked and try again on the next tick.
            }
        }, POLL_INTERVAL_MS);

        return () => {
            window.clearInterval(timer);
            controller.abort();
        };
    }, [active, serverId]);

    if (!transfer) {
        return null;
    }

    const progress = clampProgress(transfer.progress);

    return (
        <div className="pointer-events-auto absolute inset-0 z-50 flex items-center justify-center backdrop-blur-sm">
            <div
                className="flex w-full max-w-sm flex-col items-center gap-3 rounded-xl border border-sidebar-border/70 bg-background/90 px-8 py-6 text-center shadow-lg"
                role="status"
                aria-live="polite"
            >
                <div className="flex h-12 w-12 items-center justify-center rounded-full bg-muted">
                    <ArrowLeftRight className="h-6 w-6 text-muted-foreground" />
                </div>
                <div className="space-y-1">
                    <p className="text-sm font-semibold text-foreground">
                        Server transfer in progress
                    </p>
                    <p className="max-w-xs text-sm text-muted-foreground">
                        This server is being moved to another node. The console
                        and power controls will be available again once the
                        transfer completes.
                    </p>
                </div>
                <div className="flex w-full flex-col gap-1.5 pt-1">
                    <ServerTransferProgressBar
                        className="h-1.5"
                        progress={progress}
                    />
                    <div className="flex items-center justify-between text-xs text-muted-foreground">
                        <span>{STATUS_LABELS[transfer.status]}</span>
                        <span className="tabular-nums">{progress}%</span>
                    </div>
                </div>
            </div>
        </div>
    );
}
