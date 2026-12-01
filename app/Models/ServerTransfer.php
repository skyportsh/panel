<?php

namespace App\Models;

use Database\Factories\ServerTransferFactory;
use Illuminate\Database\Eloquent\Attributes\Fillable;
use Illuminate\Database\Eloquent\Factories\HasFactory;
use Illuminate\Database\Eloquent\Model;
use Illuminate\Database\Eloquent\Relations\BelongsTo;

#[
    Fillable([
        'server_id',
        'source_node_id',
        'target_node_id',
        'target_allocation_id',
        'archive_size_bytes',
        'archive_sha256',
        'progress',
        'bytes_done',
        'bytes_total',
        'bytes_per_second',
        'target_prepared_at',
        'source_cleaned_at',
        'source_cleanup_outcome',
        'source_cleanup_attempts',
        'source_cleanup_error',
        'status',
        'error',
    ]),
]
class ServerTransfer extends Model
{
    /** @use HasFactory<ServerTransferFactory> */
    use HasFactory;

    public function server(): BelongsTo
    {
        return $this->belongsTo(Server::class);
    }

    public function sourceNode(): BelongsTo
    {
        return $this->belongsTo(Node::class, 'source_node_id');
    }

    public function targetNode(): BelongsTo
    {
        return $this->belongsTo(Node::class, 'target_node_id');
    }

    public function targetAllocation(): BelongsTo
    {
        return $this->belongsTo(Allocation::class, 'target_allocation_id');
    }

    public const array ACTIVE_STATUSES = [
        'archiving',
        'transferring',
        'extracting',
        'completing',
    ];

    public function isActive(): bool
    {
        return in_array($this->status, self::ACTIVE_STATUSES, true);
    }

    public const string CLEANUP_REMOVED = 'removed';

    public const string CLEANUP_KEPT = 'kept';

    /**
     * State of deleting the server from the node it was transferred away from:
     * pending, retrying, removed, or kept (the server runs there again).
     */
    public function sourceCleanupState(): ?string
    {
        if ($this->status !== 'completed') {
            return null;
        }

        if ($this->source_cleaned_at !== null) {
            return $this->source_cleanup_outcome ?? self::CLEANUP_REMOVED;
        }

        return $this->source_cleanup_attempts > 0 ? 'retrying' : 'pending';
    }

    /**
     * Position of an active status in the transfer pipeline, or null for terminal statuses.
     */
    public static function phaseRank(?string $status): ?int
    {
        $rank = array_search($status, self::ACTIVE_STATUSES, true);

        return $rank === false ? null : $rank;
    }

    protected function casts(): array
    {
        return [
            'server_id' => 'integer',
            'source_node_id' => 'integer',
            'target_node_id' => 'integer',
            'target_allocation_id' => 'integer',
            'archive_size_bytes' => 'integer',
            'progress' => 'integer',
            'bytes_done' => 'integer',
            'bytes_total' => 'integer',
            'bytes_per_second' => 'integer',
            'target_prepared_at' => 'datetime',
            'source_cleaned_at' => 'datetime',
            'source_cleanup_attempts' => 'integer',
        ];
    }
}
