<?php

namespace App\Http\Controllers\Api\V1\Application;

use App\Http\Controllers\Api\V1\Concerns\FormatsApiResponses;
use App\Http\Controllers\Controller;
use App\Http\Requests\Admin\StoreLocationRequest;
use App\Http\Requests\Admin\UpdateLocationRequest;
use App\Http\Resources\Api\V1\LocationResource;
use App\Models\Location;
use Illuminate\Http\JsonResponse;
use Illuminate\Http\Request;
use Symfony\Component\HttpFoundation\Response;

class LocationController extends Controller
{
    use FormatsApiResponses;

    public function index(Request $request): JsonResponse
    {
        $query = Location::query()
            ->withCount('nodes')
            ->when($request->filled('search'), function ($q) use ($request): void {
                $search = $request->string('search')->value();
                $q->where(function ($sub) use ($search): void {
                    $sub->where('name', 'like', "%{$search}%")
                        ->orWhere('country', 'like', "%{$search}%");
                });
            })
            ->orderBy('id');

        return $this->collectionResponse(
            $this->paginateQuery($query, $request),
            'location',
            fn (Location $location): array => LocationResource::transform($location),
        );
    }

    public function store(StoreLocationRequest $request): JsonResponse
    {
        $location = Location::query()->create($request->validated());

        return $this->resourceResponse(
            'location',
            LocationResource::transform($location),
            Response::HTTP_CREATED,
        );
    }

    public function show(Location $location): JsonResponse
    {
        $location->loadCount('nodes');

        return $this->resourceResponse('location', LocationResource::transform($location));
    }

    public function update(UpdateLocationRequest $request, Location $location): JsonResponse
    {
        $location->update($request->validated());

        return $this->resourceResponse(
            'location',
            LocationResource::transform($location->fresh() ?? $location),
        );
    }

    public function destroy(Location $location): JsonResponse
    {
        $location->delete();

        return $this->emptyResponse();
    }

    public function bulkDestroy(Request $request): JsonResponse
    {
        $maxBulk = (int) config('api.limits.max_bulk_items', 100);
        $validated = $request->validate([
            'ids' => ['required', 'array', 'min:1', "max:{$maxBulk}"],
            'ids.*' => ['required', 'integer', 'exists:locations,id'],
        ]);

        $count = Location::query()->whereIn('id', $validated['ids'])->delete();

        return $this->resourceResponse('bulk_location_deletion', [
            'deleted_count' => $count,
        ]);
    }
}
