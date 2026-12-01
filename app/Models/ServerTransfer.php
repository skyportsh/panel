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
        ];
    }
}
