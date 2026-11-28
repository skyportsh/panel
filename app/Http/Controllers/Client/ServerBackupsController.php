<?php

namespace App\Http\Controllers\Client;

use App\Http\Controllers\Client\Concerns\AuthorizesServerAccess;
use App\Http\Controllers\Controller;
use App\Models\Backup;
use App\Models\Server;
use App\Models\ServerUser;
use Illuminate\Http\RedirectResponse;
use Illuminate\Http\Request;
use Illuminate\Support\Facades\DB;
use Illuminate\Support\Facades\Http;
use Illuminate\Support\Facades\Redirect;
use Illuminate\Support\Str;
use Inertia\Inertia;
use Inertia\Response;
use Symfony\Component\HttpFoundation\StreamedResponse;
use Throwable;

class ServerBackupsController extends Controller
{
    use AuthorizesServerAccess;

    private const int STALE_IN_PROGRESS_MINUTES = 30;

    public function index(Request $request, Server $server): Response
    {
        $this->authorizeServerAccess($request, $server, ServerUser::PERMISSION_BACKUP_READ);

        $backups = $server->backups()
            ->orderByDesc('created_at')
            ->get()
            ->map(fn (Backup $backup): array => [
                'id' => $backup->id,
                'name' => $backup->name,
                'uuid' => $backup->uuid,
                'size_bytes' => $backup->size_bytes,
                'checksum' => $backup->checksum,
                'status' => $backup->status,
                'error' => $backup->error,
                'completed_at' => $backup->completed_at?->toIso8601String(),
                'created_at' => $backup->created_at?->toIso8601String(),
            ])
            ->all();

        return Inertia::render('server/backups', [
            'server' => [
                'id' => $server->id,
                'name' => $server->name,
                'status' => $server->status,
                'backup_limit' => $server->backup_limit,
            ],
            'backups' => $backups,
        ]);
    }

    public function store(Request $request, Server $server): RedirectResponse
    {
        $this->authorizeServerAccess($request, $server, ServerUser::PERMISSION_BACKUP_CREATE);

        $validated = $request->validate([
            'name' => ['required', 'string', 'max:255'],
        ], [
            'name.required' => 'Please enter a backup name.',
        ]);

        $result = DB::transaction(function () use ($server, $validated): array {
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
                'name' => $validated['name'],
                'uuid' => Str::uuid()->toString(),
                'status' => 'creating',
            ]);

            return [
                'error' => null,
                'backup' => $backup,
            ];
        });

        if ($result['error'] !== null) {
            return Redirect::back()->withErrors([
                'name' => $result['error'],
            ]);
        }

        /** @var Backup $backup */
        $backup = $result['backup'];

        $this->dispatchBackupToDaemon($server, $backup, 'create');

        return Redirect::back()->with('success', 'Backup is being created.');
    }

    public function restore(Request $request, Server $server, Backup $backup): RedirectResponse
    {
        $this->authorizeServerAccess($request, $server, ServerUser::PERMISSION_BACKUP_RESTORE);

        $restoringBackup = DB::transaction(function () use ($server, $backup): Backup {
            $lockedBackup = Backup::query()->lockForUpdate()->findOrFail($backup->id);

            abort_unless($lockedBackup->server_id === $server->id, 422, 'This backup does not belong to this server.');
            abort_unless($lockedBackup->status === 'completed', 422, 'This backup is not in a completed state.');

            $lockedBackup->update(['status' => 'restoring']);

            return $lockedBackup;
        });

        $this->dispatchBackupToDaemon($server, $restoringBackup, 'restore');

        return Redirect::back()->with('success', 'Backup is being restored. Server files will be replaced.');
    }

    public function download(Request $request, Server $server, Backup $backup): StreamedResponse|RedirectResponse
    {
        $this->authorizeServerAccess($request, $server, ServerUser::PERMISSION_BACKUP_DOWNLOAD);

        abort_unless($backup->server_id === $server->id, 422, 'This backup does not belong to this server.');
        abort_unless($backup->status === 'completed', 422, 'This backup is not ready for download.');

        $server->loadMissing('node.credential');

        $callbackToken = $server->node->credential?->daemon_callback_token;
        $daemonUuid = $server->node->daemon_uuid;

        if (! $callbackToken || ! $daemonUuid) {
            return Redirect::back()->with('warning', 'Could not connect to the daemon.');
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
            return Redirect::back()->with('warning', 'Could not connect to the daemon.');
        }

        if (! $response->successful()) {
            $response->toPsrResponse()->getBody()->close();

            return Redirect::back()->with('warning', 'Could not download the backup from the daemon.');
        }

        return response()->streamDownload(
            function () use ($response): void {
                $body = $response->toPsrResponse()->getBody();

                try {
                    while (! $body->eof()) {
                        echo $body->read(8192);
                        flush();
                    }
                } finally {
                    $body->close();
                }
            },
            "{$backup->name}.tar.gz",
            [
                'Content-Type' => 'application/gzip',
                'X-Content-Type-Options' => 'nosniff',
            ],
        );
    }

    public function destroy(Request $request, Server $server, Backup $backup): RedirectResponse
    {
        $this->authorizeServerAccess($request, $server, ServerUser::PERMISSION_BACKUP_DELETE);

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

        $this->dispatchBackupToDaemon($server, $deletedBackup, 'delete');

        return Redirect::back()->with('success', 'Backup deleted.');
    }

    private function dispatchBackupToDaemon(Server $server, Backup $backup, string $action): void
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
            // Daemon may be offline; the backup will be picked up later
        }
    }
}
