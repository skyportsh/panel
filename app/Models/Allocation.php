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

    protected function casts(): array
    {
        return [
            'node_id' => 'integer',
            'port' => 'integer',
            'server_id' => 'integer',
        ];
    }
}
