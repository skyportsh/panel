<?php

namespace App\Http\Controllers\Client;

use App\Http\Controllers\Client\Concerns\AuthorizesServerAccess;
use App\Http\Controllers\Controller;
use App\Models\Backup;
use App\Models\Server;
use App\Models\ServerUser;
use App\Services\ServerBackupService;
use Illuminate\Http\RedirectResponse;
use Illuminate\Http\Request;
use Illuminate\Support\Facades\Redirect;
use Inertia\Inertia;
use Inertia\Response;
use Symfony\Component\HttpFoundation\StreamedResponse;

class ServerBackupsController extends Controller
{
    use AuthorizesServerAccess;

    public function __construct(
        private ServerBackupService $serverBackupService,
    ) {}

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

        $this->serverBackupService->create($server, (string) $validated['name']);

        return Redirect::back()->with('success', 'Backup is being created.');
    }

    public function restore(Request $request, Server $server, Backup $backup): RedirectResponse
    {
        $this->authorizeServerAccess($request, $server, ServerUser::PERMISSION_BACKUP_RESTORE);

        $this->serverBackupService->restore($server, $backup);

        return Redirect::back()->with('success', 'Backup is being restored. Server files will be replaced.');
    }

    public function download(Request $request, Server $server, Backup $backup): StreamedResponse|RedirectResponse
    {
        $this->authorizeServerAccess($request, $server, ServerUser::PERMISSION_BACKUP_DOWNLOAD);

        $download = $this->serverBackupService->openDownloadStream($server, $backup);

        if (! $download['ok'] || $download['response'] === null) {
            return Redirect::back()->with('warning', (string) $download['error']);
        }

        $response = $download['response'];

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
            $download['filename'],
            [
                'Content-Type' => 'application/gzip',
                'X-Content-Type-Options' => 'nosniff',
            ],
        );
    }

    public function destroy(Request $request, Server $server, Backup $backup): RedirectResponse
    {
        $this->authorizeServerAccess($request, $server, ServerUser::PERMISSION_BACKUP_DELETE);

        $this->serverBackupService->delete($server, $backup);

        return Redirect::back()->with('success', 'Backup deleted.');
    }
}
