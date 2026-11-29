<?php

namespace App\Http\Controllers\Api\V1\Application;

use App\Http\Controllers\Api\V1\Concerns\FormatsApiResponses;
use App\Http\Controllers\Controller;
use App\Http\Requests\Admin\StoreDatabaseHostRequest;
use App\Http\Requests\Admin\UpdateDatabaseHostRequest;
use App\Http\Resources\Api\V1\DatabaseHostResource;
use App\Models\DatabaseHost;
use App\Services\DatabaseHostService;
use Illuminate\Http\JsonResponse;
use Illuminate\Http\Request;
use Symfony\Component\HttpFoundation\Response;

class DatabaseHostController extends Controller
{
    use FormatsApiResponses;

    public function __construct(
        private DatabaseHostService $databaseHostService,
    ) {}

    public function index(Request $request): JsonResponse
    {
        $includes = $this->requestedIncludes($request, ['node', 'databases']);
        $relations = [];

        if (in_array('node', $includes, true)) {
            $relations[] = 'node:id,name';
        }

        if (in_array('databases', $includes, true)) {
            $relations[] = 'databases';
        }

        $query = DatabaseHost::query()
            ->with($relations)
            ->withCount('databases')
            ->when($request->filled('node_id'), fn ($q) => $q->where('node_id', $request->integer('node_id')))
            ->when($request->filled('search'), function ($q) use ($request): void {
                $search = $request->string('search')->value();
                $q->where(function ($sub) use ($search): void {
                    $sub->where('name', 'like', "%{$search}%")
                        ->orWhere('host', 'like', "%{$search}%")
                        ->orWhere('username', 'like', "%{$search}%");
                });
            })
            ->orderBy('id');

        return $this->collectionResponse(
            $this->paginateQuery($query, $request),
            'database_host',
            fn (DatabaseHost $host): array => DatabaseHostResource::transform($host),
        );
    }

    public function store(StoreDatabaseHostRequest $request): JsonResponse
    {
        $host = $this->databaseHostService->create($request->validated());
        $host->loadCount('databases')->load('node:id,name');

        return $this->resourceResponse(
            'database_host',
            DatabaseHostResource::transform($host),
            Response::HTTP_CREATED,
        );
    }

    public function show(DatabaseHost $databaseHost): JsonResponse
    {
        $databaseHost->loadCount('databases')->load(['node:id,name', 'databases']);

        return $this->resourceResponse('database_host', DatabaseHostResource::transform($databaseHost));
    }

    public function update(UpdateDatabaseHostRequest $request, DatabaseHost $databaseHost): JsonResponse
    {
        $host = $this->databaseHostService->update($databaseHost, $request->validated());
        $host->loadCount('databases');

        return $this->resourceResponse('database_host', DatabaseHostResource::transform($host));
    }

    public function testConnection(DatabaseHost $databaseHost): JsonResponse
    {
        $this->databaseHostService->testConnection($databaseHost);

        return $this->resourceResponse('database_host_connection', [
            'database_host_id' => $databaseHost->id,
            'connected' => true,
        ]);
    }

    public function destroy(DatabaseHost $databaseHost): JsonResponse
    {
        $this->databaseHostService->delete($databaseHost);

        return $this->emptyResponse();
    }

    public function bulkDestroy(Request $request): JsonResponse
    {
        $maxBulk = (int) config('api.limits.max_bulk_items', 100);
        $validated = $request->validate([
            'ids' => ['required', 'array', 'min:1', "max:{$maxBulk}"],
            'ids.*' => ['required', 'integer', 'exists:database_hosts,id'],
        ]);

        $count = $this->databaseHostService->bulkDelete($validated['ids']);

        return $this->resourceResponse('bulk_database_host_deletion', [
            'deleted_count' => $count,
        ]);
    }
}
