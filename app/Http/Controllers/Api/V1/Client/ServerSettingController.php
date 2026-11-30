<?php

namespace App\Http\Controllers\Api\V1\Client;

use App\Http\Controllers\Api\V1\Concerns\AuthorizesApiServerAccess;
use App\Http\Controllers\Api\V1\Concerns\FormatsApiResponses;
use App\Http\Controllers\Controller;
use App\Http\Requests\Client\UpdateServerGeneralRequest;
use App\Http\Requests\Client\UpdateServerStartupRequest;
use App\Models\Server;
use App\Models\ServerUser;
use App\Services\AppSettingsService;
use App\Services\ServerRemoteUpdateService;
use App\Support\CargoRuntimeImage;
use Illuminate\Http\JsonResponse;
use Illuminate\Http\Request;
use Symfony\Component\HttpFoundation\Response;

class ServerSettingController extends Controller
{
    use AuthorizesApiServerAccess;
    use FormatsApiResponses;

    public function __construct(
        private AppSettingsService $appSettingsService,
        private ServerRemoteUpdateService $serverRemoteUpdateService,
    ) {}

    public function show(Request $request, Server $server): JsonResponse
    {
        $this->authorizeApiServerAccess($request, $server, ServerUser::PERMISSION_SETTINGS_READ);

        $server->loadMissing(['allocation', 'cargo', 'node']);
        $effectiveDockerImage = CargoRuntimeImage::resolve(
            $server->cargo->docker_images,
            $server->docker_image,
        );

        return $this->resourceResponse('server_settings', [
            'id' => $server->id,
            'name' => $server->name,
            'status' => $server->status,
            'docker_image' => $server->docker_image,
            'effective_docker_image' => $effectiveDockerImage,
            'effective_docker_image_label' => CargoRuntimeImage::labelFor(
                $server->cargo->docker_images,
                $server->docker_image,
            ),
            'startup_command' => $server->startup_command_override ?? $server->cargo->startup_command,
            'startup_command_override' => $server->startup_command_override,
            'docker_image_override' => $server->docker_image_override,
            'cargo' => [
                'id' => $server->cargo->id,
                'name' => $server->cargo->name,
                'docker_images' => collect($server->cargo->docker_images ?? [])
                    ->map(fn (string $image, string $label): array => [
                        'image' => $image,
                        'label' => $label,
                    ])
                    ->values()
                    ->all(),
            ],
            'sftp' => [
                'host' => $server->sftpHost($this->appSettingsService->usesAllocationIpForSftp()),
                'port' => $server->node->sftp_port,
            ],
        ]);
    }

    public function updateGeneral(UpdateServerGeneralRequest $request, Server $server): JsonResponse
    {
        $this->authorizeApiServerAccess($request, $server, ServerUser::PERMISSION_SETTINGS_RENAME);

        $server->loadMissing(['allocation', 'cargo', 'node.credential', 'user']);
        $targetServer = clone $server;
        $server->update(['name' => $request->validated('name')]);
        $server->refresh()->loadMissing(['allocation', 'cargo', 'node.credential', 'user']);

        $synced = $this->serverRemoteUpdateService->push($targetServer, $server);

        return $this->resourceResponse(
            'server_settings',
            [
                'id' => $server->id,
                'name' => $server->name,
            ],
            Response::HTTP_OK,
            ['daemon_synced' => $synced],
        );
    }

    public function updateStartup(UpdateServerStartupRequest $request, Server $server): JsonResponse
    {
        $this->authorizeApiServerAccess($request, $server, ServerUser::PERMISSION_SETTINGS_STARTUP);

        $server->loadMissing(['allocation', 'cargo', 'node.credential', 'user']);
        $targetServer = clone $server;
        $server->update(['docker_image' => $request->validated('docker_image')]);
        $server->refresh()->loadMissing(['allocation', 'cargo', 'node.credential', 'user']);

        $synced = $this->serverRemoteUpdateService->push($targetServer, $server);

        return $this->resourceResponse(
            'server_settings',
            [
                'id' => $server->id,
                'docker_image' => $server->docker_image,
                'effective_docker_image' => CargoRuntimeImage::resolve(
                    $server->cargo->docker_images,
                    $server->docker_image,
                ),
            ],
            Response::HTTP_OK,
            ['daemon_synced' => $synced],
        );
    }
}
