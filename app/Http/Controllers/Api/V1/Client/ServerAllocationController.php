<?php

namespace App\Http\Controllers\Api\V1\Client;

use App\Http\Controllers\Api\V1\Concerns\AuthorizesApiServerAccess;
use App\Http\Controllers\Api\V1\Concerns\FormatsApiResponses;
use App\Http\Controllers\Controller;
use App\Http\Requests\Client\UpdateServerPrimaryAllocationRequest;
use App\Http\Resources\Api\V1\AllocationResource;
use App\Models\Allocation;
use App\Models\Server;
use App\Models\ServerUser;
use App\Services\AppSettingsService;
use App\Services\ServerAllocationService;
use Illuminate\Http\JsonResponse;
use Illuminate\Http\Request;
use Symfony\Component\HttpFoundation\Response;

class ServerAllocationController extends Controller
{
    use AuthorizesApiServerAccess;
    use FormatsApiResponses;

    public function __construct(
        private AppSettingsService $appSettingsService,
        private ServerAllocationService $serverAllocationService,
    ) {}

    public function index(Request $request, Server $server): JsonResponse
    {
        $this->authorizeApiServerAccess($request, $server, ServerUser::PERMISSION_ALLOCATION_READ);

        $allocations = Allocation::query()
            ->where('node_id', $server->node_id)
            ->where(function ($query) use ($server): void {
                $query->where('server_id', $server->id)
                    ->orWhere('id', $server->allocation_id);
            })
            ->whereDoesntHave('server', fn ($query) => $query->where('id', '!=', $server->id))
            ->orderByRaw('id = ? DESC', [$server->allocation_id])
            ->orderBy('port')
            ->get();

        return $this->collectionResponse(
            $allocations,
            'allocation',
            fn (Allocation $allocation): array => AllocationResource::transform(
                $allocation,
                $allocation->id === $server->allocation_id,
            ),
            [
                'allocations_enabled' => $this->appSettingsService->allocationsEnabled(),
                'allocation_limit' => $server->allocation_limit ?? $this->appSettingsService->allocationsLimit(),
            ],
        );
    }

    public function store(Request $request, Server $server): JsonResponse
    {
        $this->authorizeApiServerAccess($request, $server, ServerUser::PERMISSION_ALLOCATION_CREATE);

        $allocation = $this->serverAllocationService->claim($server);

        return $this->resourceResponse(
            'allocation',
            AllocationResource::transform($allocation, false),
            Response::HTTP_CREATED,
        );
    }

    public function updatePrimary(UpdateServerPrimaryAllocationRequest $request, Server $server): JsonResponse
    {
        $this->authorizeApiServerAccess($request, $server, ServerUser::PERMISSION_ALLOCATION_UPDATE);

        $allocationId = (int) $request->validated('allocation_id');
        $ownsAllocation = Allocation::query()
            ->whereKey($allocationId)
            ->where('node_id', $server->node_id)
            ->where(function ($query) use ($server): void {
                $query->where('server_id', $server->id)
                    ->orWhere('id', $server->allocation_id);
            })
            ->exists();

        abort_unless($ownsAllocation, Response::HTTP_NOT_FOUND, 'The requested allocation could not be found.');

        $result = $this->serverAllocationService->setPrimary(
            $server,
            $allocationId,
        );

        $allocation = Allocation::query()->findOrFail($result['server']->allocation_id);

        return $this->resourceResponse(
            'allocation',
            AllocationResource::transform($allocation, true),
            Response::HTTP_OK,
            ['daemon_synced' => $result['synced'], 'unchanged' => $result['unchanged']],
        );
    }

    public function destroy(Request $request, Server $server, Allocation $allocation): JsonResponse
    {
        $this->authorizeApiServerAccess($request, $server, ServerUser::PERMISSION_ALLOCATION_DELETE);
        abort_unless(
            $allocation->node_id === $server->node_id && $allocation->server_id === $server->id,
            Response::HTTP_NOT_FOUND,
            'The requested allocation could not be found.',
        );

        $this->serverAllocationService->release($server, $allocation);

        return $this->emptyResponse();
    }
}
