<?php

namespace App\Http\Controllers\Api\V1\Application;

use App\Http\Controllers\Api\V1\Concerns\FormatsApiResponses;
use App\Http\Controllers\Controller;
use App\Http\Requests\Admin\StoreServerAllocationRequest;
use App\Http\Requests\Client\UpdateServerPrimaryAllocationRequest;
use App\Http\Resources\Api\V1\AllocationResource;
use App\Models\Allocation;
use App\Models\Server;
use App\Services\AppSettingsService;
use App\Services\ServerAllocationService;
use Illuminate\Http\JsonResponse;
use Symfony\Component\HttpFoundation\Response;

class ServerAllocationController extends Controller
{
    use FormatsApiResponses;

    public function __construct(
        private AppSettingsService $appSettingsService,
        private ServerAllocationService $serverAllocationService,
    ) {}

    public function index(Server $server): JsonResponse
    {
        $allocations = Allocation::query()
            ->forServer($server)
            ->get();

        $extraCount = max(0, $allocations->count() - ($server->allocation_id !== null ? 1 : 0));

        return $this->collectionResponse(
            $allocations,
            'allocation',
            fn (Allocation $allocation): array => AllocationResource::transform(
                $allocation,
                $allocation->id === $server->allocation_id,
            ),
            [
                'allocation_limit' => $server->allocation_limit,
                'effective_allocation_limit' => $server->allocation_limit ?? $this->appSettingsService->allocationsLimit(),
                'extra_allocations_count' => $extraCount,
            ],
        );
    }

    public function store(StoreServerAllocationRequest $request, Server $server): JsonResponse
    {
        $result = $this->serverAllocationService->assign($server, $request->allocationId());

        return $this->resourceResponse(
            'allocation',
            AllocationResource::transform($result['allocation'], false),
            Response::HTTP_CREATED,
            ['daemon_synced' => $result['synced']],
        );
    }

    public function updatePrimary(UpdateServerPrimaryAllocationRequest $request, Server $server): JsonResponse
    {
        $allocationId = (int) $request->validated('allocation_id');
        $ownsAllocation = Allocation::query()
            ->forServer($server)
            ->whereKey($allocationId)
            ->exists();

        abort_unless($ownsAllocation, Response::HTTP_NOT_FOUND, 'The requested allocation could not be found.');

        $result = $this->serverAllocationService->setPrimary($server, $allocationId);
        $allocation = Allocation::query()->findOrFail($result['server']->allocation_id);

        return $this->resourceResponse(
            'allocation',
            AllocationResource::transform($allocation, true),
            Response::HTTP_OK,
            ['daemon_synced' => $result['synced'], 'unchanged' => $result['unchanged']],
        );
    }

    public function destroy(Server $server, Allocation $allocation): JsonResponse
    {
        abort_unless(
            $allocation->node_id === $server->node_id && $allocation->server_id === $server->id,
            Response::HTTP_NOT_FOUND,
            'The requested allocation could not be found.',
        );

        $this->serverAllocationService->release($server, $allocation);

        return $this->emptyResponse();
    }
}
