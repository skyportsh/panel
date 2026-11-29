<?php

namespace App\Http\Controllers\Api\V1\Application;

use App\Http\Controllers\Api\V1\Concerns\FormatsApiResponses;
use App\Http\Controllers\Controller;
use App\Http\Resources\Api\V1\CargoResource;
use App\Models\Cargo;
use App\Services\CargoDefinitionService;
use App\Services\DepotCatalogService;
use Illuminate\Http\JsonResponse;
use Illuminate\Support\Str;
use Illuminate\Validation\ValidationException;
use InvalidArgumentException;
use Symfony\Component\HttpFoundation\Response;

class DepotController extends Controller
{
    use FormatsApiResponses;

    public function __construct(
        private CargoDefinitionService $cargoDefinitionService,
        private DepotCatalogService $depotCatalog,
    ) {}

    public function index(): JsonResponse
    {
        $payload = $this->depotCatalog->payload();

        return $this->resourceResponse('depot_catalog', $payload);
    }

    public function install(string $key): JsonResponse
    {
        $item = $this->resolve($key);

        $payload = $this->cargoDefinitionService->compile(
            $this->depotCatalog->buildDefinition($item),
        );

        $existing = Cargo::query()->where('slug', $payload['slug'])->first();

        if ($existing !== null) {
            return $this->resourceResponse(
                'cargo',
                CargoResource::transform($existing),
                Response::HTTP_OK,
                ['already_installed' => true],
            );
        }

        $cargo = Cargo::query()->create($payload);

        return $this->resourceResponse(
            'cargo',
            CargoResource::transform($cargo),
            Response::HTTP_CREATED,
            ['already_installed' => false],
        );
    }

    public function destroy(string $key): JsonResponse
    {
        $item = $this->resolve($key);
        $slug = Str::slug((string) $item['name']);

        $cargo = Cargo::query()->where('slug', $slug)->first();

        if ($cargo === null) {
            return $this->emptyResponse();
        }

        $serverCount = $cargo->servers()->count();

        if ($serverCount > 0) {
            throw ValidationException::withMessages([
                'key' => $item['name'].' is used by '.$serverCount.' '.Str::plural('server', $serverCount).'. Remove them first.',
            ]);
        }

        $cargo->delete();

        return $this->emptyResponse();
    }

    /**
     * @return array<string, mixed>
     */
    private function resolve(string $key): array
    {
        try {
            return $this->depotCatalog->findOrFail($key);
        } catch (InvalidArgumentException $exception) {
            throw ValidationException::withMessages([
                'key' => $exception->getMessage(),
            ]);
        }
    }
}
