<?php

namespace App\Http\Controllers\Api\V1\Application;

use App\Http\Controllers\Api\V1\Concerns\FormatsApiResponses;
use App\Http\Controllers\Controller;
use App\Http\Requests\Admin\StoreNodeAllocationRequest;
use App\Http\Resources\Api\V1\AllocationResource;
use App\Models\Allocation;
use App\Models\Node;
use App\Services\NodeAllocationService;
use Illuminate\Http\JsonResponse;
use Illuminate\Http\Request;
use Symfony\Component\HttpFoundation\Response;

class NodeAllocationController extends Controller
{
    use FormatsApiResponses;

    public function __construct(
        private NodeAllocationService $nodeAllocationService,
    ) {}

    public function index(Request $request, Node $node): JsonResponse
    {
        $status = $request->filled('status') ? $request->string('status')->value() : null;
        $hasAssignedFilter = $request->has('assigned') || in_array($status, ['free', 'assigned'], true);
        $filterAssigned = $status !== null && in_array($status, ['free', 'assigned'], true)
            ? $status === 'assigned'
            : $request->boolean('assigned');

        $query = $node->allocations()
            ->with('server:id,allocation_id')
            ->when($hasAssignedFilter, function ($q) use ($filterAssigned): void {
                if ($filterAssigned) {
                    $q->where(function ($inner): void {
                        $inner->whereNotNull('server_id')->orWhereHas('server');
                    });
                } else {
                    $q->whereNull('server_id')->doesntHave('server');
                }
            })
            ->when($request->filled('search'), function ($q) use ($request): void {
                $search = trim($request->string('search')->value());
                $q->where(function ($inner) use ($search): void {
                    $inner->where('bind_ip', 'like', "%{$search}%")
                        ->orWhere('ip_alias', 'like', "%{$search}%");
                    if (ctype_digit($search)) {
                        $inner->orWhere('port', (int) $search);
                    }
                });
            })
            ->orderBy('port')
            ->orderBy('id');

        return $this->collectionResponse(
            $this->paginateQuery($query, $request),
            'allocation',
            fn (Allocation $allocation): array => AllocationResource::transform($allocation),
        );
    }

    public function store(StoreNodeAllocationRequest $request, Node $node): JsonResponse
    {
        $created = $this->nodeAllocationService->create($node, $request->validated());

        return $this->collectionResponse(
            $created,
            'allocation',
            fn (Allocation $allocation): array => AllocationResource::transform($allocation),
            ['created_count' => $created->count()],
        )->setStatusCode(Response::HTTP_CREATED);
    }

    public function destroy(Node $node, Allocation $allocation): JsonResponse
    {
        $this->nodeAllocationService->delete($node, $allocation);

        return $this->emptyResponse();
    }

    public function bulkDestroy(Request $request, Node $node): JsonResponse
    {
        $maxBulk = (int) config('api.limits.max_bulk_items', 100);
        $validated = $request->validate([
            'ids' => ['required', 'array', 'min:1', "max:{$maxBulk}"],
            'ids.*' => ['required', 'integer', 'exists:allocations,id'],
        ]);

        $count = $this->nodeAllocationService->bulkDelete($node, $validated['ids']);

        return $this->resourceResponse('bulk_allocation_deletion', [
            'deleted_count' => $count,
        ]);
    }
}
