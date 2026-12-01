import {
    Check,
    CircleAlert,
    CircleCheck,
    CircleX,
    Info,
    Trash2,
} from 'lucide-react';
import { useEffect, useState } from 'react';
import { ServerTransferProgressBar } from '@/components/server-transfer-progress-bar';
import { Button } from '@/components/ui/button';
import { Spinner } from '@/components/ui/spinner';
import { formatBytes, formatDuration } from '@/lib/format';
import {
    clampProgress,
    type ServerTransferSnapshot,
    type ServerTransferStatus,
} from '@/lib/server-transfer';
import { cn } from '@/lib/utils';

const STEPS: { status: ServerTransferStatus; label: string }[] = [
    { status: 'archiving', label: 'Archive' },
    { status: 'transferring', label: 'Upload' },
    { status: 'extracting', label: 'Extract' },
    { status: 'completed', label: 'Done' },
];

const STATUS_LABELS: Record<ServerTransferStatus, string> = {
    archiving: 'Archiving',
    transferring: 'Uploading',
    extracting: 'Extracting',
    completing: 'Finalizing',
    completed: 'Completed',
    failed: 'Failed',
    cancelled: 'Cancelled',
};

function useNow(enabled: boolean): number {
    const [now, setNow] = useState(() => Date.now());

    useEffect(() => {
        if (!enabled) {
            return;
        }

        const timer = window.setInterval(() => setNow(Date.now()), 1000);

        return () => window.clearInterval(timer);
    }, [enabled]);

    return now;
}

function stepIndex(status: ServerTransferStatus): number {
    if (status === 'completing') {
        return 2;
    }

    const index = STEPS.findIndex((step) => step.status === status);

    return index === -1 ? 0 : index;
}

function phaseDescription(transfer: ServerTransferSnapshot): string {
    const hasBytes = (transfer.bytes_done ?? 0) > 0;
    const target = transfer.target_node ?? 'the target node';

    switch (transfer.status) {
        case 'archiving':
            return hasBytes
                ? 'Compressing server files'
                : 'Stopping the server and scanning files';
        case 'transferring':
            return hasBytes
                ? `Uploading archive to ${target}`
                : `Preparing ${target}`;
        case 'extracting':
        case 'completing':
            return `${target} is verifying and unpacking the archive`;
        case 'completed':
            return `Server now runs on ${target}`;
        case 'cancelled':
            return 'The transfer was cancelled. The server stayed on its original node.';
        case 'failed':
            return 'The server stayed on its original node.';
    }
}

function title(transfer: ServerTransferSnapshot): string {
    if (transfer.is_active) {
        return 'Transfer in progress';
    }

    switch (transfer.status) {
        case 'completed':
            return 'Transfer completed';
        case 'cancelled':
            return 'Transfer cancelled';
        default:
            return 'Transfer failed';
    }
}

function SourceCleanupNotice({
    transfer,
}: {
    transfer: ServerTransferSnapshot;
}) {
    const source = transfer.source_node ?? 'the previous node';

    switch (transfer.source_cleanup) {
        case 'removed':
            return (
                <p className="flex items-center gap-1.5 text-xs text-muted-foreground">
                    <Trash2 className="h-3.5 w-3.5 shrink-0" />
                    Server files were removed from {source}.
                </p>
            );
        case 'kept':
            return (
                <p className="flex items-center gap-1.5 text-xs text-muted-foreground">
                    <Info className="h-3.5 w-3.5 shrink-0" />
                    The server runs on {source} again, so its files there were
                    kept.
                </p>
            );
        case 'retrying':
            return (
                <div className="flex gap-2 rounded-md border border-amber-500/20 bg-amber-500/5 px-3 py-2 text-xs text-amber-600 dark:text-amber-400">
                    <CircleAlert className="h-3.5 w-3.5 shrink-0" />
                    <span className="break-words">
                        Could not remove the old copy from {source} yet
                        {transfer.source_cleanup_error
                            ? ` (${transfer.source_cleanup_error})`
                            : ''}
                        . It is retried automatically, including when the node
                        comes back online.
                    </span>
                </div>
            );
        default:
            return (
                <p className="flex items-center gap-1.5 text-xs text-muted-foreground">
                    <Spinner className="h-3 w-3" />
                    Removing the old copy from {source}…
                </p>
            );
    }
}

export function ServerTransferProgress({
    transfer,
    onCancel,
    cancelling,
}: {
    transfer: ServerTransferSnapshot;
    onCancel?: () => void;
    cancelling?: boolean;
}) {
    const now = useNow(transfer.is_active);
    const isFailed =
        transfer.status === 'failed' || transfer.status === 'cancelled';
    const isCompleted = transfer.status === 'completed';
    const progress = clampProgress(transfer.progress);
    const currentStep = isCompleted ? STEPS.length : stepIndex(transfer.status);
    const isMeasuredPhase =
        transfer.status === 'archiving' || transfer.status === 'transferring';
    const isUnpacking =
        transfer.status === 'extracting' || transfer.status === 'completing';

    const bytesDone = transfer.bytes_done ?? 0;
    const bytesTotal = transfer.bytes_total ?? 0;
    const rate = transfer.bytes_per_second ?? 0;
    const showBytes = isMeasuredPhase && bytesTotal > 0 && bytesDone > 0;
    const etaSeconds =
        showBytes && rate > 0 ? (bytesTotal - bytesDone) / rate : null;

    const startedAt = transfer.started_at
        ? new Date(transfer.started_at).getTime()
        : null;
    const endedAt = transfer.is_active
        ? now
        : transfer.updated_at
          ? new Date(transfer.updated_at).getTime()
          : null;
    const elapsedSeconds =
        startedAt !== null && endedAt !== null
            ? (endedAt - startedAt) / 1000
            : null;

    return (
        <div className="flex flex-col gap-4">
            <div className="rounded-md bg-sidebar p-1">
                <div className="flex flex-col gap-5 rounded-md border border-sidebar-accent bg-background p-5">
                    <div className="flex items-start justify-between gap-4">
                        <div className="min-w-0">
                            <p className="text-sm font-medium text-foreground">
                                {title(transfer)}
                            </p>
                            <p className="truncate text-xs text-muted-foreground">
                                {transfer.source_node ?? '—'} →{' '}
                                {transfer.target_node ?? '—'}
                            </p>
                        </div>
                        <span
                            className={cn(
                                'inline-flex shrink-0 items-center gap-1 rounded-full px-2 py-0.5 text-[11px] font-medium',
                                isFailed
                                    ? 'bg-destructive/10 text-destructive'
                                    : isCompleted
                                      ? 'bg-emerald-500/10 text-emerald-600 dark:text-emerald-400'
                                      : 'bg-primary/10 text-primary',
                            )}
                        >
                            {transfer.is_active ? (
                                <Spinner className="h-2.5 w-2.5" />
                            ) : isCompleted ? (
                                <CircleCheck className="h-2.5 w-2.5" />
                            ) : (
                                <CircleX className="h-2.5 w-2.5" />
                            )}
                            {STATUS_LABELS[transfer.status]}
                        </span>
                    </div>

                    <div className="flex flex-col gap-2">
                        <div className="flex items-end justify-between gap-4">
                            <span className="text-2xl font-semibold tracking-tight text-foreground tabular-nums">
                                {progress}%
                            </span>
                            {elapsedSeconds !== null && (
                                <span className="text-xs text-muted-foreground tabular-nums">
                                    {transfer.is_active ? 'Elapsed' : 'Took'}{' '}
                                    {formatDuration(elapsedSeconds)}
                                </span>
                            )}
                        </div>
                        <ServerTransferProgressBar
                            className="h-2"
                            progress={progress}
                            tone={
                                isFailed
                                    ? 'destructive'
                                    : isCompleted
                                      ? 'success'
                                      : 'default'
                            }
                            pulsing={isUnpacking}
                        />
                        <div className="flex flex-wrap items-center justify-between gap-x-4 gap-y-1 text-xs text-muted-foreground">
                            <span>{phaseDescription(transfer)}</span>
                            {showBytes && (
                                <span className="tabular-nums">
                                    {formatBytes(bytesDone)} /{' '}
                                    {formatBytes(bytesTotal)}
                                    {rate > 0 && ` · ${formatBytes(rate)}/s`}
                                    {etaSeconds !== null &&
                                        ` · ~${formatDuration(etaSeconds)} left`}
                                </span>
                            )}
                        </div>
                    </div>

                    <ol className="grid grid-cols-4 gap-2">
                        {STEPS.map((step, index) => {
                            const done = index < currentStep;
                            const current =
                                index === currentStep && transfer.is_active;
                            const failedHere =
                                isFailed && index === currentStep;

                            return (
                                <li
                                    key={step.status}
                                    className="flex flex-col gap-1.5"
                                >
                                    <div
                                        className={cn(
                                            'h-1 rounded-full',
                                            done
                                                ? isCompleted
                                                    ? 'bg-emerald-500'
                                                    : 'bg-primary'
                                                : current
                                                  ? 'bg-primary/40'
                                                  : failedHere
                                                    ? 'bg-destructive/60'
                                                    : 'bg-muted',
                                        )}
                                    />
                                    <div
                                        className={cn(
                                            'flex items-center gap-1 text-[11px]',
                                            done || current
                                                ? 'font-medium text-foreground'
                                                : failedHere
                                                  ? 'font-medium text-destructive'
                                                  : 'text-muted-foreground',
                                        )}
                                    >
                                        {done && <Check className="h-3 w-3" />}
                                        {current && (
                                            <Spinner className="h-3 w-3" />
                                        )}
                                        {step.label}
                                    </div>
                                </li>
                            );
                        })}
                    </ol>

                    {isCompleted && transfer.source_cleanup && (
                        <SourceCleanupNotice transfer={transfer} />
                    )}

                    {transfer.error && isFailed && (
                        <div className="flex gap-2 rounded-md border border-destructive/20 bg-destructive/5 px-3 py-2 text-xs text-destructive">
                            <CircleAlert className="h-3.5 w-3.5 shrink-0" />
                            <span className="break-words">
                                {transfer.error}
                            </span>
                        </div>
                    )}
                </div>
            </div>

            {transfer.is_active && onCancel && (
                <div className="flex items-center gap-4">
                    <Button
                        variant="secondary"
                        size="sm"
                        onClick={onCancel}
                        disabled={cancelling}
                    >
                        {cancelling && <Spinner />}
                        Cancel transfer
                    </Button>
                </div>
            )}
        </div>
    );
}
