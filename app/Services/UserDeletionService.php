<?php

namespace App\Services;

use App\Models\Allocation;
use App\Models\ApiKey;
use App\Models\Server;
use App\Models\User;
use App\Services\Api\ApiKeyService;
use App\Services\Database\ServerDatabaseCleanupService;
use Illuminate\Support\Facades\DB;
use Illuminate\Support\Facades\Log;
use Illuminate\Support\Facades\Schema;

class UserDeletionService
{
    public function __construct(
        private ServerRemoteUpdateService $serverRemoteUpdateService,
        private ServerDatabaseCleanupService $serverDatabaseCleanupService,
        private ApiKeyService $apiKeyService,
    ) {}

    /**
     * @return array{deleted_users: int, deleted_servers: int, remote_failures: int}
     */
    public function delete(User $user): array
    {
        $result = $this->deleteByIds([$user->id]);

        if ($result['deleted_users'] > 0) {
            $user->exists = false;
        }

        return $result;
    }

    /**
     * @param  array<int, int|string>  $userIds
     * @return array{deleted_users: int, deleted_servers: int, remote_failures: int}
     */
    public function deleteByIds(array $userIds): array
    {
        $normalizedIds = collect($userIds)
            ->map(static fn (int|string $id): int => (int) $id)
            ->unique()
            ->sort()
            ->values()
            ->all();

        if ($normalizedIds === []) {
            return [
                'deleted_users' => 0,
                'deleted_servers' => 0,
                'remote_failures' => 0,
            ];
        }

        /** @var array<int, true> $notifiedServerIds */
        $notifiedServerIds = [];
        $remoteFailures = 0;
        $maxAttempts = 3;

        for ($attempt = 1; $attempt <= $maxAttempts; $attempt++) {
            $servers = Server::query()
                ->with(['node.credential'])
                ->whereIn('user_id', $normalizedIds)
                ->orderBy('id')
                ->get();

            foreach ($servers as $server) {
                if (isset($notifiedServerIds[$server->id])) {
                    continue;
                }

                $notifiedServerIds[$server->id] = true;

                if (! $this->serverRemoteUpdateService->delete($server)) {
                    $remoteFailures++;

                    Log::warning('Failed to notify skyportd to remove server during user deletion.', [
                        'server_id' => $server->id,
                        'user_id' => $server->user_id,
                        'node_id' => $server->node_id,
                    ]);
                }

                $remoteFailures += $this->serverDatabaseCleanupService->dropAllForServer($server);
            }

            $isFinalAttempt = $attempt === $maxAttempts;

            $committed = DB::transaction(function () use (
                $normalizedIds,
                $notifiedServerIds,
                $isFinalAttempt,
            ): ?array {
                $lockedUsers = User::query()
                    ->whereIn('id', $normalizedIds)
                    ->orderBy('id')
                    ->lockForUpdate()
                    ->get(['id', 'email']);

                $lockedUserIds = $lockedUsers->pluck('id')->all();

                if ($lockedUserIds === []) {
                    return [
                        'deleted_users' => 0,
                        'deleted_servers' => 0,
                        'unnotified_server_ids' => [],
                        'api_key_records' => [],
                    ];
                }

                $lockedServerIds = Server::query()
                    ->whereIn('user_id', $lockedUserIds)
                    ->orderBy('id')
                    ->lockForUpdate()
                    ->pluck('id')
                    ->all();

                $unnotifiedServerIds = [];

                foreach ($lockedServerIds as $serverId) {
                    if (! isset($notifiedServerIds[$serverId])) {
                        $unnotifiedServerIds[] = $serverId;
                    }
                }

                if ($unnotifiedServerIds !== [] && ! $isFinalAttempt) {
                    return null;
                }

                if ($lockedServerIds !== []) {
                    Allocation::query()
                        ->whereIn('server_id', $lockedServerIds)
                        ->update(['server_id' => null]);

                    Server::query()
                        ->whereIn('id', $lockedServerIds)
                        ->delete();
                }

                $lockedApiKeyRecords = [];

                if (Schema::hasTable('api_keys')) {
                    $ownedKeys = ApiKey::query()
                        ->whereIn('user_id', $lockedUserIds)
                        ->get(['id', 'type', 'identifier', 'token_hash']);

                    $ownedIds = $ownedKeys->pluck('id')->all();
                    $descendants = $this->apiKeyService->collectDescendantKeys($ownedIds);

                    foreach ([...$ownedKeys->all(), ...$descendants] as $keyRecord) {
                        $lockedApiKeyRecords[] = [
                            'type' => (string) $keyRecord->type,
                            'identifier' => (string) $keyRecord->identifier,
                            'token_hash' => (string) $keyRecord->token_hash,
                        ];
                    }
                }

                $resetTable = config('auth.passwords.users.table', 'password_reset_tokens');
                $resetTable = is_string($resetTable) && $resetTable !== ''
                    ? $resetTable
                    : 'password_reset_tokens';

                $lockedUserEmails = $lockedUsers
                    ->pluck('email')
                    ->filter(static fn (mixed $email): bool => is_string($email) && trim($email) !== '')
                    ->map(static fn (string $email): string => mb_strtolower(trim($email)))
                    ->unique()
                    ->values()
                    ->all();

                if ($lockedUserEmails !== [] && Schema::hasTable($resetTable)) {
                    foreach (array_chunk($lockedUserEmails, 500) as $emailChunk) {
                        DB::table($resetTable)
                            ->whereIn(DB::raw('LOWER(email)'), $emailChunk)
                            ->delete();
                    }
                }

                $deletedUsers = User::query()
                    ->whereIn('id', $lockedUserIds)
                    ->delete();

                return [
                    'deleted_users' => $deletedUsers,
                    'deleted_servers' => count($lockedServerIds),
                    'unnotified_server_ids' => $unnotifiedServerIds,
                    'api_key_records' => $lockedApiKeyRecords,
                ];
            });

            if ($committed !== null) {
                foreach ($committed['api_key_records'] as $keyRecord) {
                    $this->apiKeyService->flushCacheForKeyRecord(
                        $keyRecord['type'],
                        $keyRecord['identifier'],
                        $keyRecord['token_hash'],
                    );
                }

                foreach ($committed['unnotified_server_ids'] as $unnotifiedServerId) {
                    $remoteFailures++;

                    Log::warning('Server was assigned during user deletion after retry limit and could not be removed from skyportd.', [
                        'server_id' => $unnotifiedServerId,
                    ]);
                }

                return [
                    'deleted_users' => $committed['deleted_users'],
                    'deleted_servers' => $committed['deleted_servers'],
                    'remote_failures' => $remoteFailures,
                ];
            }
        }

        return [
            'deleted_users' => 0,
            'deleted_servers' => 0,
            'remote_failures' => $remoteFailures,
        ];
    }
}
