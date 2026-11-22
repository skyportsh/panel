<?php

use Illuminate\Database\Migrations\Migration;
use Illuminate\Support\Facades\DB;
use Illuminate\Support\Facades\Schema;

return new class extends Migration
{
    public function up(): void
    {
        if (
            ! Schema::hasTable('servers')
            || ! Schema::hasTable('allocations')
            || ! Schema::hasColumn('servers', 'allocation_id')
            || ! Schema::hasColumn('allocations', 'server_id')
        ) {
            return;
        }

        DB::transaction(function (): void {
            // Deterministically resolve duplicate primary allocations so at most
            // one server references each allocation_id.
            $duplicateAllocationIds = DB::table('servers')
                ->whereNotNull('allocation_id')
                ->select('allocation_id')
                ->groupBy('allocation_id')
                ->havingRaw('COUNT(*) > 1')
                ->pluck('allocation_id');

            foreach ($duplicateAllocationIds as $allocationId) {
                $serverIds = DB::table('servers')
                    ->where('allocation_id', $allocationId)
                    ->orderBy('id')
                    ->pluck('id')
                    ->map(static fn (mixed $id): int => (int) $id)
                    ->all();

                if (count($serverIds) <= 1) {
                    continue;
                }

                $currentOwnerId = DB::table('allocations')
                    ->where('id', $allocationId)
                    ->value('server_id');

                $winnerId = ($currentOwnerId !== null && in_array((int) $currentOwnerId, $serverIds, true))
                    ? (int) $currentOwnerId
                    : $serverIds[0];

                $loserIds = array_values(array_filter(
                    $serverIds,
                    static fn (int $id): bool => $id !== $winnerId,
                ));

                DB::table('servers')
                    ->whereIn('id', $loserIds)
                    ->where('allocation_id', $allocationId)
                    ->update(['allocation_id' => null]);

                DB::table('allocations')
                    ->where('id', $allocationId)
                    ->update(['server_id' => $winnerId]);
            }

            // Sync allocations.server_id for all remaining primary allocations.
            DB::table('servers')
                ->whereNotNull('allocation_id')
                ->select(['id', 'allocation_id'])
                ->orderBy('id')
                ->chunkById(500, function ($servers): void {
                    foreach ($servers as $server) {
                        DB::table('allocations')
                            ->where('id', $server->allocation_id)
                            ->where(function ($query) use ($server): void {
                                $query->whereNull('server_id')
                                    ->orWhere('server_id', '!=', $server->id);
                            })
                            ->update(['server_id' => $server->id]);
                    }
                });
        });
    }

    public function down(): void
    {
        // Data reconciliation migration; intentionally irreversible.
    }
};
