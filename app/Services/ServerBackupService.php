<?php

namespace App\Services;

use App\Models\Backup;
use App\Models\Server;
use Illuminate\Http\Client\Response;
use Illuminate\Support\Facades\DB;
use Illuminate\Support\Facades\Http;
use Illuminate\Support\Str;
use Illuminate\Validation\ValidationException;
use Throwable;

class ServerBackupService
{
    public const int STALE_IN_PROGRESS_MINUTES = 30;

    public function create(Server $server, string $name): Backup
    {
        $result = DB::transaction(function () use ($server, $name): array {
            $lockedServer = Server::query()->lockForUpdate()->findOrFail($server->id);

            if ($lockedServer->backup_limit <= 0) {
                return [
                    'error' => 'Backups are disabled for this server.',
                    'backup' => null,
                ];
            }

            $activeCount = $lockedServer->backups()
                ->whereIn('status', Backup::QUOTA_STATUSES)
                ->count();

            if ($activeCount >= $lockedServer->backup_limit) {
                return [
                    'error' => "You have reached the backup limit of {$lockedServer->backup_limit}.",
                    'backup' => null,
                ];
            }

            $backup = Backup::query()->create([
                'server_id' => $lockedServer->id,
                'name' => $name,
                'uuid' => Str::uuid()->toString(),
                'status' => 'creating',
            ]);

            return [
                'error' => null,
                'backup' => $backup,
            ];
        });

        if ($result['error'] !== null) {
            throw ValidationException::withMessages([
                'name' => $result['error'],
            ]);
        }

        /** @var Backup $backup */
        $backup = $result['backup'];

        $this->dispatchToDaemon($server, $backup, 'create');

        return $backup;
    }

    public function restore(Server $server, Backup $backup): Backup
    {
        $restoringBackup = DB::transaction(function () use ($server, $backup): Backup {
            $lockedBackup = Backup::query()->lockForUpdate()->findOrFail($backup->id);

            abort_unless($lockedBackup->server_id === $server->id, 422, 'This backup does not belong to this server.');
            abort_unless($lockedBackup->status === 'completed', 422, 'This backup is not in a completed state.');

            $lockedBackup->update(['status' => 'restoring']);

            return $lockedBackup;
        });

        $this->dispatchToDaemon($server, $restoringBackup, 'restore');

        return $restoringBackup;
    }

    /**
     * @return array{ok: bool, response: ?Response, filename: string, error: ?string}
     */
    public function openDownloadStream(Server $server, Backup $backup): array
    {
        abort_unless($backup->server_id === $server->id, 422, 'This backup does not belong to this server.');
        abort_unless($backup->status === 'completed', 422, 'This backup is not ready for download.');

        $server->loadMissing('node.credential');

        $callbackToken = $server->node->credential?->daemon_callback_token;
        $daemonUuid = $server->node->daemon_uuid;

        if (! $callbackToken || ! $daemonUuid) {
            return [
                'ok' => false,
                'response' => null,
                'filename' => "{$backup->name}.tar.gz",
                'error' => 'Could not connect to the daemon.',
            ];
        }

        try {
            $url = $server->node->daemonUrl(
                sprintf(
                    '/api/daemon/servers/%d/backups/%s/download',
                    $server->id,
                    rawurlencode($backup->uuid),
                ),
            );

            $response = Http::timeout(300)
                ->withoutRedirecting()
                ->withToken($callbackToken)
                ->withOptions(['stream' => true])
                ->get($url, [
                    'panel_version' => config('app.version'),
                    'protocol_version' => config('app.protocol_version'),
                    'uuid' => $daemonUuid,
                ]);
        } catch (Throwable) {
            return [
                'ok' => false,
                'response' => null,
                'filename' => "{$backup->name}.tar.gz",
                'error' => 'Could not connect to the daemon.',
            ];
        }

        if (! $response->successful()) {
            $response->toPsrResponse()->getBody()->close();

            return [
                'ok' => false,
                'response' => null,
                'filename' => "{$backup->name}.tar.gz",
                'error' => 'Could not download the backup from the daemon.',
            ];
        }

        return [
            'ok' => true,
            'response' => $response,
            'filename' => "{$backup->name}.tar.gz",
            'error' => null,
        ];
    }

    public function delete(Server $server, Backup $backup): void
    {
        $deletedBackup = DB::transaction(function () use ($server, $backup): Backup {
            $lockedBackup = Backup::query()->lockForUpdate()->findOrFail($backup->id);

            abort_unless($lockedBackup->server_id === $server->id, 422, 'This backup does not belong to this server.');

            $isInProgress = in_array($lockedBackup->status, ['creating', 'restoring'], true);
            $isStale = $lockedBackup->updated_at !== null
                && $lockedBackup->updated_at->lte(now()->subMinutes(self::STALE_IN_PROGRESS_MINUTES));

            abort_if(
                $isInProgress && ! $isStale,
                422,
                'Cannot delete a backup while it is being created or restored.',
            );

            $lockedBackup->delete();

            return $lockedBackup;
        });

        $this->dispatchToDaemon($server, $deletedBackup, 'delete');
    }

    private function dispatchToDaemon(Server $server, Backup $backup, string $action): void
    {
        $server->loadMissing('node.credential');

        $callbackToken = $server->node->credential?->daemon_callback_token;
        $daemonUuid = $server->node->daemon_uuid;

        if (! $callbackToken || ! $daemonUuid) {
            return;
        }

        try {
            $url = $server->node->daemonUrl(
                sprintf('/api/daemon/servers/%d/backups', $server->id),
            );

            Http::timeout(10)
                ->withoutRedirecting()
                ->acceptJson()
                ->withToken($callbackToken)
                ->post($url, [
                    'action' => $action,
                    'backup_id' => $backup->id,
                    'backup_uuid' => $backup->uuid,
                    'backup_name' => $backup->name,
                    'panel_version' => config('app.version'),
                    'protocol_version' => config('app.protocol_version'),
                    'uuid' => $daemonUuid,
                ]);
        } catch (Throwable) {
            // Daemon may be offline; the backup will be picked up later.
        }
    }
}
