<?php

namespace App\Services;

use App\Contracts\DatabaseProvisioner;
use App\Models\DatabaseHost;
use Illuminate\Support\Facades\DB;
use Illuminate\Validation\ValidationException;
use Throwable;

class DatabaseHostService
{
    /**
     * @param  array<string, mixed>  $validated
     */
    public function create(array $validated): DatabaseHost
    {
        return DatabaseHost::query()->create($validated);
    }

    /**
     * @param  array<string, mixed>  $validated
     */
    public function update(DatabaseHost $databaseHost, array $validated): DatabaseHost
    {
        if (! isset($validated['password']) || $validated['password'] === null) {
            unset($validated['password']);
        }

        $databaseHost->update($validated);

        return $databaseHost->fresh('node:id,name') ?? $databaseHost;
    }

    public function testConnection(DatabaseHost $databaseHost): void
    {
        try {
            app(DatabaseProvisioner::class)->testConnection($databaseHost);
        } catch (Throwable $exception) {
            throw ValidationException::withMessages([
                'host' => $exception->getMessage(),
            ]);
        }
    }

    public function delete(DatabaseHost $databaseHost): void
    {
        $blocked = DB::transaction(function () use ($databaseHost): bool {
            $locked = DatabaseHost::query()->lockForUpdate()->findOrFail($databaseHost->id);

            if ($locked->databases()->exists()) {
                return true;
            }

            $locked->delete();

            return false;
        });

        if ($blocked) {
            throw ValidationException::withMessages([
                'host' => 'Cannot delete a database host that still has active server databases.',
            ]);
        }
    }

    /**
     * @param  array<int, int|string>  $ids
     */
    public function bulkDelete(array $ids): int
    {
        $normalizedIds = collect($ids)
            ->map(static fn (int|string $id): int => (int) $id)
            ->unique()
            ->sort()
            ->values()
            ->all();

        $blocked = DB::transaction(function () use ($normalizedIds): bool {
            $lockedHosts = DatabaseHost::query()
                ->whereIn('id', $normalizedIds)
                ->orderBy('id')
                ->lockForUpdate()
                ->get();

            foreach ($lockedHosts as $host) {
                if ($host->databases()->exists()) {
                    return true;
                }
            }

            DatabaseHost::query()->whereIn('id', $normalizedIds)->delete();

            return false;
        });

        if ($blocked) {
            throw ValidationException::withMessages([
                'host' => 'Cannot delete database hosts that still have active server databases.',
            ]);
        }

        return count($normalizedIds);
    }
}
