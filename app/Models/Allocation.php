<?php

namespace App\Models;

use Database\Factories\AllocationFactory;
use Illuminate\Database\Eloquent\Attributes\Fillable;
use Illuminate\Database\Eloquent\Builder;
use Illuminate\Database\Eloquent\Factories\HasFactory;
use Illuminate\Database\Eloquent\Model;
use Illuminate\Database\Eloquent\Relations\BelongsTo;
use Illuminate\Database\Eloquent\Relations\HasOne;

#[Fillable(['node_id', 'server_id', 'bind_ip', 'port', 'ip_alias'])]
class Allocation extends Model
{
    /** @use HasFactory<AllocationFactory> */
    use HasFactory;

    public function node(): BelongsTo
    {
        return $this->belongsTo(Node::class);
    }

    public function server(): HasOne
    {
        return $this->hasOne(Server::class);
    }

    /**
     * Scope allocations assigned to a server, ordering the primary allocation first.
     */
    public function scopeForServer(Builder $query, Server $server): Builder
    {
        return $query
            ->where('node_id', $server->node_id)
            ->where(function (Builder $inner) use ($server): void {
                $inner->where('server_id', $server->id)
                    ->when(
                        $server->allocation_id !== null,
                        fn (Builder $q) => $q->orWhere('id', $server->allocation_id),
                    );
            })
            ->whereDoesntHave('server', fn (Builder $inner) => $inner->where('id', '!=', $server->id))
            ->when(
                $server->allocation_id !== null,
                fn (Builder $q) => $q->orderByRaw('CASE WHEN id = ? THEN 0 ELSE 1 END', [$server->allocation_id]),
            )
            ->orderBy('port')
            ->orderBy('id');
    }

    /**
     * Exclude allocations reserved as the target of an active server transfer.
     */
    public function scopeWithoutActiveTransferReservation(Builder $query, ?int $exceptServerId = null): Builder
    {
        return $query->whereNotExists(function ($subquery) use ($exceptServerId): void {
            $subquery->selectRaw('1')
                ->from('server_transfers')
                ->whereColumn('server_transfers.target_allocation_id', 'allocations.id')
                ->whereIn('server_transfers.status', ServerTransfer::ACTIVE_STATUSES)
                ->when(
                    $exceptServerId !== null,
                    fn ($inner) => $inner->where('server_transfers.server_id', '!=', $exceptServerId),
                );
        });
    }

    public function isAssignedToAnotherServer(?int $exceptServerId = null): bool
    {
        $assignedViaServer = Server::query()
            ->where('allocation_id', $this->id)
            ->when(
                $exceptServerId !== null,
                fn (Builder $query) => $query->where('id', '!=', $exceptServerId),
            )
            ->exists();

        return $assignedViaServer || ($this->server_id !== null && $this->server_id !== $exceptServerId);
    }

    public function isReservedByActiveTransfer(?int $exceptServerId = null): bool
    {
        return ServerTransfer::query()
            ->where('target_allocation_id', $this->id)
            ->whereIn('status', ServerTransfer::ACTIVE_STATUSES)
            ->when(
                $exceptServerId !== null,
                fn ($query) => $query->where('server_id', '!=', $exceptServerId),
            )
            ->exists();
    }

    public function unavailabilityReason(int $nodeId, ?int $exceptServerId = null): ?string
    {
        if ($this->node_id !== $nodeId) {
            return 'The selected allocation does not belong to the selected node.';
        }

        if ($this->isAssignedToAnotherServer($exceptServerId)) {
            return 'The selected allocation is already assigned to another server.';
        }

        if ($this->isReservedByActiveTransfer($exceptServerId)) {
            return 'The selected allocation is reserved for an in-progress server transfer.';
        }

        return null;
    }

    protected function casts(): array
    {
        return [
            'node_id' => 'integer',
            'port' => 'integer',
            'server_id' => 'integer',
        ];
    }
}
