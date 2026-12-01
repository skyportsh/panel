import { clampProgress } from '@/lib/server-transfer';
import { cn } from '@/lib/utils';

type Tone = 'default' | 'success' | 'destructive';

const TONE_CLASSES: Record<Tone, string> = {
    default: 'bg-primary',
    success: 'bg-emerald-500',
    destructive: 'bg-destructive',
};

export function ServerTransferProgressBar({
    progress,
    tone = 'default',
    pulsing = false,
    className,
}: {
    progress: number;
    tone?: Tone;
    pulsing?: boolean;
    className?: string;
}) {
    const value = clampProgress(progress);

    return (
        <div
            className={cn('overflow-hidden rounded-full bg-muted', className)}
            role="progressbar"
            aria-valuemin={0}
            aria-valuemax={100}
            aria-valuenow={value}
            aria-label="Transfer progress"
        >
            <div
                className={cn(
                    'h-full rounded-full transition-[width] duration-1000 ease-linear',
                    TONE_CLASSES[tone],
                    pulsing && 'animate-pulse',
                )}
                style={{ width: `${value}%` }}
            />
        </div>
    );
}
