<?php

namespace App\Services;

use App\Models\Allocation;
use App\Models\Node;
use App\Models\ServerTransfer;
use Illuminate\Support\Collection;
use Illuminate\Support\Str;
use Illuminate\Validation\ValidationException;

class NodeAllocationService
{
    /**
     * @param  array<string, mixed>  $validated
     * @return Collection<int, Allocation>
     */
    public function create(Node $node, array $validated): Collection
    {
        $bindIp = (string) $validated['bind_ip'];
        $ipAlias = ($validated['ip_alias'] ?? null) ?: $node->fqdn;
        $ports = $validated['mode'] === 'range'
            ? range((int) $validated['start_port'], (int) $validated['end_port'])
            : [(int) $validated['port']];

        $created = collect();

        foreach ($ports as $port) {
            $created->push(
                Allocation::query()->firstOrCreate(
                    [
                        'node_id' => $node->id,
                        'bind_ip' => $bindIp,
                        'port' => $port,
                    ],
                    [
                        'ip_alias' => $ipAlias,
                    ],
                ),
            );
        }

        return $created;
    }

    public function delete(Node $node, Allocation $allocation): void
    {
        if ($allocation->node_id !== $node->id) {
            throw ValidationException::withMessages([
                'allocation' => 'This allocation does not belong to this node.',
            ]);
        }

        if ($allocation->server_id !== null || $allocation->server()->exists()) {
            throw ValidationException::withMessages([
                'allocation' => 'This allocation is assigned to a server and cannot be deleted.',
            ]);
        }

        if ($allocation->isReservedByActiveTransfer()) {
            throw ValidationException::withMessages([
                'allocation' => 'This allocation is reserved for an in-progress server transfer and cannot be deleted.',
            ]);
        }

        $allocation->delete();
    }

    /**
     * @param  array<int, int|string>  $ids
     */
    public function bulkDelete(Node $node, array $ids): int
    {
        $assignedCount = Allocation::query()
            ->whereIn('id', $ids)
            ->where('node_id', $node->id)
            ->where(function ($query): void {
                $query->whereNotNull('server_id')
                    ->orWhereHas('server')
                    ->orWhereIn('id', ServerTransfer::query()
                        ->select('target_allocation_id')
                        ->whereIn('status', ServerTransfer::ACTIVE_STATUSES));
            })
            ->count();

        if ($assignedCount > 0) {
            throw ValidationException::withMessages([
                'allocation' => $assignedCount.' '.Str::plural('allocation', $assignedCount).' assigned to a server and cannot be deleted.',
            ]);
        }

        return Allocation::query()
            ->whereIn('id', $ids)
            ->where('node_id', $node->id)
            ->whereNull('server_id')
            ->doesntHave('server')
            ->withoutActiveTransferReservation()
            ->delete();
    }
}
