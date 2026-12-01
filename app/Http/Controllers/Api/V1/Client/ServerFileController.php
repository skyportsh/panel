<?php

namespace App\Http\Controllers\Api\V1\Client;

use App\Http\Controllers\Api\V1\Concerns\AuthorizesApiServerAccess;
use App\Http\Controllers\Api\V1\Concerns\FormatsApiResponses;
use App\Http\Controllers\Controller;
use App\Http\Requests\Client\ArchiveServerFilesRequest;
use App\Http\Requests\Client\CopyServerFilesRequest;
use App\Http\Requests\Client\DestroyServerFilesRequest;
use App\Http\Requests\Client\ExtractServerArchiveRequest;
use App\Http\Requests\Client\MoveServerFilesRequest;
use App\Http\Requests\Client\RenameServerFileRequest;
use App\Http\Requests\Client\ShowServerFileContentsRequest;
use App\Http\Requests\Client\StoreServerDirectoryRequest;
use App\Http\Requests\Client\StoreServerFileRequest;
use App\Http\Requests\Client\UpdateServerFileContentsRequest;
use App\Http\Requests\Client\UpdateServerFilePermissionsRequest;
use App\Http\Requests\Client\UploadServerFileRequest;
use App\Models\Server;
use App\Models\ServerUser;
use App\Services\ServerFilesystemService;
use Illuminate\Http\JsonResponse;
use Illuminate\Http\Request;
use Illuminate\Http\UploadedFile;
use InvalidArgumentException;
use Symfony\Component\HttpFoundation\Response;

class ServerFileController extends Controller
{
    use AuthorizesApiServerAccess;
    use FormatsApiResponses;

    public function __construct(
        private ServerFilesystemService $serverFilesystemService,
    ) {}

    public function index(Request $request, Server $server): JsonResponse
    {
        $this->authorizeApiServerAccess($request, $server, ServerUser::PERMISSION_FILE_READ);
        $path = trim((string) $request->query('path', ''), '/');

        return $this->runFilesystemCall(
            'directory_listing',
            fn (): array => $this->serverFilesystemService->listDirectory($server, $path),
        );
    }

    public function contents(ShowServerFileContentsRequest $request, Server $server): JsonResponse
    {
        $this->authorizeApiServerAccess($request, $server, ServerUser::PERMISSION_FILE_READ);

        return $this->runFilesystemCall(
            'file_contents',
            fn (): array => $this->serverFilesystemService->readFile($server, $request->validated('path')),
        );
    }

    public function storeFile(StoreServerFileRequest $request, Server $server): JsonResponse
    {
        $this->authorizeApiServerAccess($request, $server, ServerUser::PERMISSION_FILE_CREATE);

        return $this->runFilesystemCall(
            'file_entry',
            fn (): array => $this->serverFilesystemService->createFile(
                $server,
                (string) $request->validated('path', ''),
                $request->validated('name'),
            ),
            Response::HTTP_CREATED,
        );
    }

    public function storeDirectory(StoreServerDirectoryRequest $request, Server $server): JsonResponse
    {
        $this->authorizeApiServerAccess($request, $server, ServerUser::PERMISSION_FILE_CREATE);

        return $this->runFilesystemCall(
            'file_entry',
            fn (): array => $this->serverFilesystemService->createDirectory(
                $server,
                (string) $request->validated('path', ''),
                $request->validated('name'),
            ),
            Response::HTTP_CREATED,
        );
    }

    public function updateContents(UpdateServerFileContentsRequest $request, Server $server): JsonResponse
    {
        $this->authorizeApiServerAccess($request, $server, ServerUser::PERMISSION_FILE_UPDATE);

        return $this->runFilesystemCall(
            'file_write',
            fn (): array => $this->serverFilesystemService->writeFile(
                $server,
                $request->validated('path'),
                $request->validated('contents'),
            ),
        );
    }

    public function destroy(DestroyServerFilesRequest $request, Server $server): JsonResponse
    {
        $this->authorizeApiServerAccess($request, $server, ServerUser::PERMISSION_FILE_DELETE);

        return $this->runFilesystemCall(
            'file_delete',
            fn (): array => $this->serverFilesystemService->deleteFiles($server, $request->validated('paths')),
        );
    }

    public function rename(RenameServerFileRequest $request, Server $server): JsonResponse
    {
        $this->authorizeApiServerAccess($request, $server, ServerUser::PERMISSION_FILE_UPDATE);

        return $this->runFilesystemCall(
            'file_rename',
            fn (): array => $this->serverFilesystemService->renameFile(
                $server,
                $request->validated('path'),
                $request->validated('name'),
            ),
        );
    }

    public function move(MoveServerFilesRequest $request, Server $server): JsonResponse
    {
        $this->authorizeApiServerAccess($request, $server, ServerUser::PERMISSION_FILE_UPDATE);

        return $this->runFilesystemCall(
            'file_move',
            fn (): array => $this->serverFilesystemService->moveFiles(
                $server,
                $request->validated('paths'),
                $request->validated('destination'),
            ),
        );
    }

    public function copy(CopyServerFilesRequest $request, Server $server): JsonResponse
    {
        $this->authorizeApiServerAccess($request, $server, ServerUser::PERMISSION_FILE_CREATE);

        return $this->runFilesystemCall(
            'file_copy',
            fn (): array => $this->serverFilesystemService->copyFiles(
                $server,
                $request->validated('paths'),
                $request->validated('destination'),
            ),
        );
    }

    public function updatePermissions(UpdateServerFilePermissionsRequest $request, Server $server): JsonResponse
    {
        $this->authorizeApiServerAccess($request, $server, ServerUser::PERMISSION_FILE_UPDATE);

        return $this->runFilesystemCall(
            'file_permissions',
            fn (): array => $this->serverFilesystemService->updatePermissions(
                $server,
                $request->validated('paths'),
                $request->validated('permissions'),
            ),
        );
    }

    public function archive(ArchiveServerFilesRequest $request, Server $server): JsonResponse
    {
        $this->authorizeApiServerAccess($request, $server, ServerUser::PERMISSION_FILE_CREATE);

        return $this->runFilesystemCall(
            'file_archive',
            fn (): array => $this->serverFilesystemService->createArchive(
                $server,
                $request->validated('paths'),
                (string) $request->validated('path', ''),
                $request->validated('name'),
            ),
        );
    }

    public function extract(ExtractServerArchiveRequest $request, Server $server): JsonResponse
    {
        $this->authorizeApiServerAccess($request, $server, ServerUser::PERMISSION_FILE_CREATE);

        return $this->runFilesystemCall(
            'file_extract',
            fn (): array => $this->serverFilesystemService->extractArchive(
                $server,
                $request->validated('path'),
                (string) $request->validated('destination', ''),
            ),
        );
    }

    public function upload(UploadServerFileRequest $request, Server $server): JsonResponse
    {
        $this->authorizeApiServerAccess($request, $server, ServerUser::PERMISSION_FILE_CREATE);

        $file = $request->file('file');

        if (! $file instanceof UploadedFile) {
            return $this->errorResponse(
                'ValidationException',
                Response::HTTP_UNPROCESSABLE_ENTITY,
                'Please choose a file to upload.',
                'file',
            );
        }

        $overwrite = $this->hasEffectiveServerPermission($request, $server, ServerUser::PERMISSION_FILE_UPDATE);

        return $this->runFilesystemCall(
            'file_upload',
            fn (): array => $this->serverFilesystemService->uploadFile(
                $server,
                (string) $request->validated('path', ''),
                $file,
                overwrite: $overwrite,
            ),
            Response::HTTP_CREATED,
        );
    }

    /**
     * @param  callable(): array<string, mixed>  $callback
     */
    private function runFilesystemCall(
        string $object,
        callable $callback,
        int $status = Response::HTTP_OK,
    ): JsonResponse {
        try {
            return $this->resourceResponse($object, $callback(), $status);
        } catch (InvalidArgumentException $exception) {
            return $this->errorResponse(
                'DaemonFilesystemError',
                Response::HTTP_UNPROCESSABLE_ENTITY,
                $exception->getMessage(),
            );
        }
    }
}
