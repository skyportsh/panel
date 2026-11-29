<?php

namespace App\Http\Controllers\Api\V1\Application;

use App\Http\Controllers\Api\V1\Concerns\AuthorizesApiServerAccess;
use App\Http\Controllers\Api\V1\Concerns\FormatsApiResponses;
use App\Http\Controllers\Controller;
use App\Http\Requests\ApiKeys\StoreApiKeyRequest;
use App\Http\Requests\ApiKeys\UpdateApiKeyRequest;
use App\Http\Resources\Api\V1\ApiKeyResource;
use App\Models\ApiKey;
use App\Models\User;
use App\Services\Api\ApiKeyService;
use App\Services\Api\ApiPermissionRegistry;
use Illuminate\Http\JsonResponse;
use Illuminate\Http\Request;
use Symfony\Component\HttpFoundation\Response;

class ApiKeyController extends Controller
{
    use AuthorizesApiServerAccess;
    use FormatsApiResponses;

    public function __construct(
        private ApiKeyService $apiKeyService,
        private ApiPermissionRegistry $permissionRegistry,
    ) {}

    public function index(Request $request): JsonResponse
    {
        $query = ApiKey::query()
            ->with('user:id,name,email,is_admin')
            ->when($request->filled('type'), fn ($q) => $q->where('type', $request->string('type')->value()))
            ->when($request->filled('user_id'), fn ($q) => $q->where('user_id', $request->integer('user_id')))
            ->when($request->boolean('active_only'), function ($q): void {
                $q->whereNull('revoked_at')
                    ->where(function ($sub): void {
                        $sub->whereNull('expires_at')->orWhere('expires_at', '>', now());
                    });
            })
            ->when($request->filled('search'), function ($q) use ($request): void {
                $search = $request->string('search')->value();
                $q->where(function ($sub) use ($search): void {
                    $sub->where('name', 'like', "%{$search}%")
                        ->orWhere('identifier', 'like', "%{$search}%")
                        ->orWhereHas('user', fn ($u) => $u->where('email', 'like', "%{$search}%"));
                });
            })
            ->orderByDesc('id');

        return $this->collectionResponse(
            $this->paginateQuery($query, $request),
            'api_key',
            fn (ApiKey $key): array => ApiKeyResource::transform($key),
        );
    }

    public function store(StoreApiKeyRequest $request): JsonResponse
    {
        /** @var User $actor */
        $actor = $request->user();
        $currentKey = $this->apiKey($request);
        $validated = $request->validated();

        if (! $this->permissionRegistry->isSubsetOf(
            ApiKey::TYPE_APPLICATION,
            $validated['permissions'],
            $currentKey->permissionList(),
        )) {
            return $this->errorResponse(
                'PrivilegeEscalationDenied',
                Response::HTTP_FORBIDDEN,
                'Cannot create an Application API key with permissions beyond the authenticating API key.',
            );
        }

        $created = $this->apiKeyService->create($actor, ApiKey::TYPE_APPLICATION, $validated);
        $created['apiKey']->load('user:id,name,email,is_admin');

        return $this->resourceResponse(
            'api_key',
            ApiKeyResource::transform($created['apiKey']),
            Response::HTTP_CREATED,
            ['secret_token' => $created['plainTextToken']],
        );
    }

    public function show(ApiKey $apiKey): JsonResponse
    {
        $apiKey->load('user:id,name,email,is_admin');

        return $this->resourceResponse('api_key', ApiKeyResource::transform($apiKey));
    }

    public function update(UpdateApiKeyRequest $request, ApiKey $apiKey): JsonResponse
    {
        $currentKey = $this->apiKey($request);
        $this->ensureTargetKeyWithinEnvelope($currentKey, $apiKey);

        $validated = $request->validated();

        if (
            $apiKey->type === ApiKey::TYPE_APPLICATION
            && isset($validated['permissions'])
            && ! $this->permissionRegistry->isSubsetOf(
                ApiKey::TYPE_APPLICATION,
                $validated['permissions'],
                $currentKey->permissionList(),
            )
        ) {
            return $this->errorResponse(
                'PrivilegeEscalationDenied',
                Response::HTTP_FORBIDDEN,
                'Cannot grant permissions beyond the authenticating Application API key.',
            );
        }

        $updated = $this->apiKeyService->update($apiKey, $validated);
        $updated->load('user:id,name,email,is_admin');

        return $this->resourceResponse('api_key', ApiKeyResource::transform($updated));
    }

    public function destroy(Request $request, ApiKey $apiKey): JsonResponse
    {
        $this->ensureTargetKeyWithinEnvelope($this->apiKey($request), $apiKey);

        $this->apiKeyService->delete($apiKey);

        return $this->emptyResponse();
    }

    public function bulkDestroy(Request $request): JsonResponse
    {
        $maxBulk = (int) config('api.limits.max_bulk_items', 100);
        $validated = $request->validate([
            'ids' => ['required', 'array', 'min:1', "max:{$maxBulk}"],
            'ids.*' => ['required', 'integer', 'exists:api_keys,id'],
        ]);

        $currentKey = $this->apiKey($request);
        $targets = ApiKey::query()->whereIn('id', $validated['ids'])->get();

        foreach ($targets as $target) {
            $this->ensureTargetKeyWithinEnvelope($currentKey, $target);
        }

        $count = $this->apiKeyService->bulkDelete($validated['ids']);

        return $this->resourceResponse('bulk_api_key_deletion', [
            'deleted_count' => $count,
        ]);
    }

    private function ensureTargetKeyWithinEnvelope(ApiKey $currentKey, ApiKey $targetKey): void
    {
        if ($targetKey->type !== ApiKey::TYPE_APPLICATION) {
            return;
        }

        abort_unless(
            $this->permissionRegistry->isSubsetOf(
                ApiKey::TYPE_APPLICATION,
                $targetKey->permissionList(),
                $currentKey->permissionList(),
            ),
            Response::HTTP_FORBIDDEN,
            'Cannot modify or revoke an Application API key with broader permissions than the authenticating key.',
        );
    }
}
