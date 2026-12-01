<?php

namespace App\Http\Controllers\Api\V1\Application;

use App\Http\Controllers\Api\V1\Concerns\FormatsApiResponses;
use App\Http\Controllers\Controller;
use App\Http\Requests\Admin\ImportCargoRequest;
use App\Http\Requests\Admin\StoreCargoRequest;
use App\Http\Requests\Admin\UpdateCargoRequest;
use App\Http\Resources\Api\V1\CargoResource;
use App\Models\Cargo;
use App\Services\CargoDefinitionService;
use Illuminate\Http\JsonResponse;
use Illuminate\Http\Request;
use Illuminate\Support\Facades\Validator;
use Illuminate\Validation\Rule;
use Illuminate\Validation\ValidationException;
use InvalidArgumentException;
use Symfony\Component\HttpFoundation\Response;

class CargoController extends Controller
{
    use FormatsApiResponses;

    public function __construct(
        private CargoDefinitionService $cargoDefinitionService,
    ) {}

    public function index(Request $request): JsonResponse
    {
        $includeDefinition = $request->boolean('include_definition', true);

        $query = Cargo::query()
            ->withCount('servers')
            ->when($request->filled('source_type'), fn ($q) => $q->where('source_type', $request->string('source_type')->value()))
            ->when($request->filled('search'), function ($q) use ($request): void {
                $search = $request->string('search')->value();
                $q->where(function ($sub) use ($search): void {
                    $sub->where('name', 'like', "%{$search}%")
                        ->orWhere('author', 'like', "%{$search}%")
                        ->orWhere('description', 'like', "%{$search}%")
                        ->orWhere('slug', 'like', "%{$search}%");
                });
            })
            ->orderBy('id');

        return $this->collectionResponse(
            $this->paginateQuery($query, $request),
            'cargo',
            fn (Cargo $cargo): array => CargoResource::transform($cargo, $includeDefinition),
        );
    }

    public function store(StoreCargoRequest $request): JsonResponse
    {
        $definition = $this->cargoDefinitionService->starter($request->validated());
        $payload = $this->cargoDefinitionService->compile($definition);

        $this->validateUniqueness($payload);

        $cargo = Cargo::query()->create($payload);

        return $this->resourceResponse('cargo', CargoResource::transform($cargo), Response::HTTP_CREATED);
    }

    public function import(ImportCargoRequest $request): JsonResponse
    {
        try {
            $payload = $this->cargoDefinitionService->parseImport($request->validated('content'));
        } catch (InvalidArgumentException $exception) {
            throw ValidationException::withMessages([
                'content' => $exception->getMessage(),
            ]);
        }

        $this->validateUniqueness($payload);

        $cargo = Cargo::query()->create($payload);

        return $this->resourceResponse('cargo', CargoResource::transform($cargo), Response::HTTP_CREATED);
    }

    public function show(Cargo $cargo): JsonResponse
    {
        $cargo->loadCount('servers');

        return $this->resourceResponse('cargo', CargoResource::transform($cargo));
    }

    public function update(UpdateCargoRequest $request, Cargo $cargo): JsonResponse
    {
        try {
            $payload = $this->cargoDefinitionService->parseCargofile($request->validated('cargofile'));
        } catch (InvalidArgumentException $exception) {
            throw ValidationException::withMessages([
                'cargofile' => $exception->getMessage(),
            ]);
        }

        $this->validateUniqueness($payload, $cargo);

        $payload['requires_privileged'] = (bool) $request->validated(
            'requires_privileged',
            $cargo->requires_privileged,
        );

        $cargo->update($payload);

        return $this->resourceResponse('cargo', CargoResource::transform($cargo->fresh() ?? $cargo));
    }

    public function destroy(Cargo $cargo): JsonResponse
    {
        $cargo->delete();

        return $this->emptyResponse();
    }

    public function bulkDestroy(Request $request): JsonResponse
    {
        $maxBulk = (int) config('api.limits.max_bulk_items', 100);
        $validated = $request->validate([
            'ids' => ['required', 'array', 'min:1', "max:{$maxBulk}"],
            'ids.*' => ['required', 'integer', 'exists:cargos,id'],
        ]);

        $count = Cargo::query()->whereIn('id', $validated['ids'])->delete();

        return $this->resourceResponse('bulk_cargo_deletion', [
            'deleted_count' => $count,
        ]);
    }

    /**
     * @param  array{name: string, slug: string}  $payload
     */
    private function validateUniqueness(array $payload, ?Cargo $cargo = null): void
    {
        Validator::make(
            $payload,
            [
                'name' => ['required', Rule::unique('cargos', 'name')->ignore($cargo?->id)],
                'slug' => ['required', Rule::unique('cargos', 'slug')->ignore($cargo?->id)],
            ],
            [
                'name.unique' => 'That cargo name is already in use.',
                'slug.unique' => 'A cargo with that slug already exists.',
            ],
        )->validate();
    }
}
