<?php

namespace App\Http\Controllers\Api\V1\Application;

use App\Http\Controllers\Api\V1\Concerns\FormatsApiResponses;
use App\Http\Controllers\Controller;
use App\Http\Requests\Admin\StoreNodeRequest;
use App\Http\Requests\Admin\UpdateNodeRequest;
use App\Http\Resources\Api\V1\NodeResource;
use App\Models\Node;
use App\Services\NodeConfigurationService;
use App\Services\NodeRemoteUpdateService;
use Illuminate\Http\JsonResponse;
use Illuminate\Http\Request;
use Symfony\Component\HttpFoundation\Response;

class NodeController extends Controller
{
    use FormatsApiResponses;

    public function __construct(
        private NodeConfigurationService $nodeConfigurationService,
        private NodeRemoteUpdateService $nodeRemoteUpdateService,
    ) {}

    public function index(Request $request): JsonResponse
    {
        $includes = $this->requestedIncludes($request, ['location', 'allocations']);
        $relations = [];

        if (in_array('location', $includes, true)) {
            $relations[] = 'location:id,name,country';
        }

        if (in_array('allocations', $includes, true)) {
            $relations[] = 'allocations.server:id,allocation_id';
        }

        $query = Node::query()
            ->with($relations)
            ->withCount(['servers', 'allocations'])
            ->when($request->filled('location_id'), fn ($q) => $q->where('location_id', $request->integer('location_id')))
            ->when($request->filled('status'), fn ($q) => $q->where('status', $request->string('status')->value()))
            ->when($request->filled('search'), function ($q) use ($request): void {
                $search = $request->string('search')->value();
                $q->where(function ($sub) use ($search): void {
                    $sub->where('name', 'like', "%{$search}%")
                        ->orWhere('fqdn', 'like', "%{$search}%");
                });
            })
            ->orderBy('id');

        return $this->collectionResponse(
            $this->paginateQuery($query, $request),
            'node',
            fn (Node $node): array => NodeResource::transform($node),
        );
    }

    public function store(StoreNodeRequest $request): JsonResponse
    {
        $node = Node::query()->create([
            ...$request->validated(),
            'use_ssl' => $request->boolean('use_ssl'),
        ]);
        $node->load('location:id,name,country');

        return $this->resourceResponse('node', NodeResource::transform($node), Response::HTTP_CREATED);
    }

    public function show(Request $request, Node $node): JsonResponse
    {
        $includes = $this->requestedIncludes($request, ['location', 'allocations']);
        $relations = ['location:id,name,country'];

        if (in_array('allocations', $includes, true)) {
            $relations[] = 'allocations.server:id,allocation_id';
        }

        $node->loadMissing($relations);
        $node->loadCount(['servers', 'allocations']);

        return $this->resourceResponse('node', NodeResource::transform($node));
    }

    public function update(UpdateNodeRequest $request, Node $node): JsonResponse
    {
        $node->loadMissing('credential', 'location');
        $targetNode = clone $node;

        $node->update([
            ...$request->validated(),
            'use_ssl' => $request->boolean('use_ssl'),
        ]);

        $node->refresh()->loadMissing('location');
        $synced = $this->nodeRemoteUpdateService->push($targetNode, $node);

        return $this->resourceResponse(
            'node',
            NodeResource::transform($node),
            Response::HTTP_OK,
            ['daemon_synced' => $synced],
        );
    }

    public function destroy(Node $node): JsonResponse
    {
        $node->delete();

        return $this->emptyResponse();
    }

    public function bulkDestroy(Request $request): JsonResponse
    {
        $maxBulk = (int) config('api.limits.max_bulk_items', 100);
        $validated = $request->validate([
            'ids' => ['required', 'array', 'min:1', "max:{$maxBulk}"],
            'ids.*' => ['required', 'integer', 'exists:nodes,id'],
        ]);

        $count = Node::query()->whereIn('id', $validated['ids'])->delete();

        return $this->resourceResponse('bulk_node_deletion', [
            'deleted_count' => $count,
        ]);
    }

    public function configurationToken(Node $node): JsonResponse
    {
        $issued = $this->nodeConfigurationService->issue($node);

        return $this->resourceResponse('node_configuration_token', [
            'node_id' => $node->id,
            'status' => 'configured',
            'token' => $issued['token'],
            'expires_at' => $issued['expires_at']->toIso8601String(),
        ], Response::HTTP_CREATED);
    }
}
