<?php

namespace App\Jobs;

use App\Models\ServerTransfer;
use App\Services\ServerTransferService;
use Illuminate\Contracts\Queue\ShouldQueue;
use Illuminate\Foundation\Queue\Queueable;

/**
 * Deletes a transferred server and its files from the node it left, retrying
 * with backoff while that node is unreachable. Further retries are scheduled
 * by the node heartbeat once the node is back online.
 *
 * Not ShouldBeUnique: a released job keeps its unique lock, which would make
 * the heartbeat retry a no-op. Duplicates are harmless because the cleanup
 * decision is taken under row locks and the daemon deletion is idempotent.
 */
class CleanupTransferSource implements ShouldQueue
{
    use Queueable;

    private const array BACKOFF_SECONDS = [15, 30, 60, 120, 300, 600, 1200];

    public int $tries = 8;

    public function __construct(public int $transferId) {}

    public function handle(ServerTransferService $serverTransferService): void
    {
        $transfer = ServerTransfer::query()->find($this->transferId);

        if (! $transfer || $serverTransferService->cleanupSource($transfer)) {
            return;
        }

        $attempt = max(1, $this->attempts());

        if ($attempt < $this->tries) {
            $this->release(self::BACKOFF_SECONDS[min($attempt, count(self::BACKOFF_SECONDS)) - 1]);
        }
    }
}
