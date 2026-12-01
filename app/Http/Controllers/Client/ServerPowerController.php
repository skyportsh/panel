<?php

namespace App\Http\Controllers\Client;

use App\Http\Controllers\Client\Concerns\AuthorizesServerAccess;
use App\Http\Controllers\Controller;
use App\Http\Requests\Client\StoreServerPowerRequest;
use App\Models\Server;
use App\Models\ServerUser;
use App\Services\ServerPowerService;
use App\Support\AuditContext;
use App\Support\ServerPowerState;
use Illuminate\Http\JsonResponse;
use InvalidArgumentException;
use Symfony\Component\HttpFoundation\Response;

class ServerPowerController extends Controller
{
    use AuthorizesServerAccess;

    public function __construct(
        private ServerPowerService $serverPowerService,
        private AuditContext $auditContext,
    ) {}

    public function store(
        StoreServerPowerRequest $request,
        Server $server,
    ): JsonResponse {
        $signal = (string) $request->validated('signal');
        if ($signal === ServerPowerState::REINSTALL) {
            $this->authorizeOwnerOrAdmin(
                $request,
                $server,
                'Only the server owner or an administrator can reinstall a server.',
            );
        } else {
            $requiredPermission = ServerUser::permissionForPowerSignal($signal);

            abort_if($requiredPermission === null, Response::HTTP_FORBIDDEN, 'Unknown power signal.');

            $this->authorizeServerAccess($request, $server, $requiredPermission);
        }

        $this->auditContext->put([
            'server_id' => $server->id,
            'server_name' => $server->name,
            'signal' => $signal,
        ]);

        try {
            $server = $this->serverPowerService->dispatch(
                $server,
                $signal,
            );
        } catch (InvalidArgumentException $exception) {
            return response()->json(
                [
                    'message' => $exception->getMessage(),
                ],
                Response::HTTP_UNPROCESSABLE_ENTITY,
            );
        }

        return response()->json([
            'ok' => true,
            'server' => [
                'allowed_actions' => ServerPowerState::mapFor($server->status),
                'id' => $server->id,
                'status' => $server->status,
            ],
        ]);
    }
}
