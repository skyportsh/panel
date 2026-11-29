<?php

namespace App\Http\Controllers\Api\V1\Client;

use App\Http\Controllers\Api\V1\Concerns\AuthorizesApiServerAccess;
use App\Http\Controllers\Api\V1\Concerns\FormatsApiResponses;
use App\Http\Controllers\Controller;
use App\Http\Resources\Api\V1\BackupResource;
use App\Models\Backup;
use App\Models\Server;
use App\Models\ServerUser;
use App\Services\ServerBackupService;
use Illuminate\Http\JsonResponse;
use Illuminate\Http\Request;
use Symfony\Component\HttpFoundation\Response;
use Symfony\Component\HttpFoundation\StreamedResponse;

class ServerBackupController extends Controller
{
    use AuthorizesApiServerAccess;
    use FormatsApiResponses;

    public function __construct(
        private ServerBackupService $serverBackupService,
    ) {}

    public function index(Request $request, Server $server): JsonResponse
    {
        $this->authorizeApiServerAccess($request, $server, ServerUser::PERMISSION_BACKUP_READ);

        $query = $server->backups()->orderByDesc('id');

        if ($request->filled('status')) {
            $query->where('status', $request->string('status')->value());
        }

        return $this->collectionResponse(
            $this->paginateQuery($query, $request),
            'backup',
            fn (Backup $backup): array => BackupResource::transform($backup),
            ['backup_limit' => $server->backup_limit],
        );
    }

    public function store(Request $request, Server $server): JsonResponse
    {
        $this->authorizeApiServerAccess($request, $server, ServerUser::PERMISSION_BACKUP_CREATE);

        $validated = $request->validate([
            'name' => ['required', 'string', 'max:255'],
        ]);

        $backup = $this->serverBackupService->create($server, (string) $validated['name']);

        return $this->resourceResponse('backup', BackupResource::transform($backup), Response::HTTP_CREATED);
    }

    public function show(Request $request, Server $server, Backup $backup): JsonResponse
    {
        $this->authorizeApiServerAccess($request, $server, ServerUser::PERMISSION_BACKUP_READ);
        abort_unless($backup->server_id === $server->id, Response::HTTP_NOT_FOUND, 'The requested backup could not be found.');

        return $this->resourceResponse('backup', BackupResource::transform($backup));
    }

    public function download(Request $request, Server $server, Backup $backup): StreamedResponse|JsonResponse
    {
        $this->authorizeApiServerAccess($request, $server, ServerUser::PERMISSION_BACKUP_DOWNLOAD);
        abort_unless($backup->server_id === $server->id, Response::HTTP_NOT_FOUND, 'The requested backup could not be found.');

        $download = $this->serverBackupService->openDownloadStream($server, $backup);

        if (! $download['ok'] || $download['response'] === null) {
            return $this->errorResponse(
                'DaemonUnavailable',
                Response::HTTP_BAD_GATEWAY,
                (string) $download['error'],
            );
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

    public function restore(Request $request, Server $server, Backup $backup): JsonResponse
    {
        $this->authorizeApiServerAccess($request, $server, ServerUser::PERMISSION_BACKUP_RESTORE);
        abort_unless($backup->server_id === $server->id, Response::HTTP_NOT_FOUND, 'The requested backup could not be found.');

        $restoring = $this->serverBackupService->restore($server, $backup);

        return $this->resourceResponse('backup', BackupResource::transform($restoring));
    }

    public function destroy(Request $request, Server $server, Backup $backup): JsonResponse
    {
        $this->authorizeApiServerAccess($request, $server, ServerUser::PERMISSION_BACKUP_DELETE);
        abort_unless($backup->server_id === $server->id, Response::HTTP_NOT_FOUND, 'The requested backup could not be found.');

        $this->serverBackupService->delete($server, $backup);

        return $this->emptyResponse();
    }
}
