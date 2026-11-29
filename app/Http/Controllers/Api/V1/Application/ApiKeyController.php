<?php

namespace App\Http\Controllers\Api\V1\Application;

use App\Http\Controllers\Api\V1\Concerns\AuthorizesApiKeyDelegation;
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
    use AuthorizesApiKeyDelegation;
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
            ->where('type', ApiKey::TYPE_APPLICATION)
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

        $envelopeError = $this->validateDelegatedKeyEnvelope(
            $currentKey,
            ApiKey::TYPE_APPLICATION,
            $validated,
            isCreate: true,
        );

        if ($envelopeError !== null) {
            return $this->errorResponse(
                'PrivilegeEscalationDenied',
                Response::HTTP_FORBIDDEN,
                $envelopeError,
            );
        }

        $validated['parent_id'] = $currentKey->id;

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
        abort_unless(
            $apiKey->type === ApiKey::TYPE_APPLICATION,
            Response::HTTP_FORBIDDEN,
            'This endpoint only permits managing application API keys.',
        );

        $apiKey->load('user:id,name,email,is_admin');

        return $this->resourceResponse('api_key', ApiKeyResource::transform($apiKey));
    }

    public function update(UpdateApiKeyRequest $request, ApiKey $apiKey): JsonResponse
    {
        $currentKey = $this->apiKey($request);
        $this->ensureTargetKeyWithinDelegationEnvelope($currentKey, $apiKey, ApiKey::TYPE_APPLICATION);

        $validated = $request->validated();

        $envelopeError = $this->validateDelegatedKeyEnvelope(
            $currentKey,
            ApiKey::TYPE_APPLICATION,
            $validated,
            isCreate: false,
        );

        if ($envelopeError !== null) {
            return $this->errorResponse(
                'PrivilegeEscalationDenied',
                Response::HTTP_FORBIDDEN,
                $envelopeError,
            );
        }

        $updated = $this->apiKeyService->update($apiKey, $validated);
        $updated->load('user:id,name,email,is_admin');

        return $this->resourceResponse('api_key', ApiKeyResource::transform($updated));
    }

    public function destroy(Request $request, ApiKey $apiKey): JsonResponse
    {
        $this->ensureTargetKeyWithinDelegationEnvelope($this->apiKey($request), $apiKey, ApiKey::TYPE_APPLICATION);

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
            $this->ensureTargetKeyWithinDelegationEnvelope($currentKey, $target, ApiKey::TYPE_APPLICATION);
        }

        $count = $this->apiKeyService->bulkDelete($validated['ids']);

        return $this->resourceResponse('bulk_api_key_deletion', [
            'deleted_count' => $count,
        ]);
    }
}
