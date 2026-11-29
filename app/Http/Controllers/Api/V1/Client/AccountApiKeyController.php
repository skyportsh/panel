<?php

namespace App\Http\Controllers\Api\V1\Client;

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

class AccountApiKeyController extends Controller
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
        /** @var User $user */
        $user = $request->user();

        $query = $user->apiKeys()
            ->where('type', ApiKey::TYPE_CLIENT)
            ->orderByDesc('id');

        if ($request->filled('search')) {
            $search = $request->string('search')->value();
            $query->where(function ($sub) use ($search): void {
                $sub->where('name', 'like', "%{$search}%")
                    ->orWhere('identifier', 'like', "%{$search}%");
            });
        }

        return $this->collectionResponse(
            $this->paginateQuery($query, $request),
            'api_key',
            fn (ApiKey $key): array => ApiKeyResource::transform($key),
        );
    }

    public function store(StoreApiKeyRequest $request): JsonResponse
    {
        /** @var User $user */
        $user = $request->user();
        $currentKey = $this->apiKey($request);
        $validated = $request->validated();

        $maxKeys = (int) config('api.limits.max_keys_per_user', 50);
        if ($user->apiKeys()->where('type', ApiKey::TYPE_CLIENT)->count() >= $maxKeys) {
            return $this->errorResponse(
                'ApiKeyLimitReached',
                Response::HTTP_UNPROCESSABLE_ENTITY,
                "You have reached the maximum limit of {$maxKeys} Client API keys.",
            );
        }

        $envelopeError = $this->validateDelegatedKeyEnvelope(
            $currentKey,
            ApiKey::TYPE_CLIENT,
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

        $created = $this->apiKeyService->create($user, ApiKey::TYPE_CLIENT, $validated);

        return $this->resourceResponse(
            'api_key',
            ApiKeyResource::transform($created['apiKey']),
            Response::HTTP_CREATED,
            ['secret_token' => $created['plainTextToken']],
        );
    }

    public function show(Request $request, ApiKey $apiKey): JsonResponse
    {
        $this->ensureOwnedClientKey($request, $apiKey);

        return $this->resourceResponse('api_key', ApiKeyResource::transform($apiKey));
    }

    public function update(UpdateApiKeyRequest $request, ApiKey $apiKey): JsonResponse
    {
        $this->ensureOwnedClientKey($request, $apiKey);

        $currentKey = $this->apiKey($request);
        $this->ensureTargetKeyWithinDelegationEnvelope($currentKey, $apiKey, ApiKey::TYPE_CLIENT);

        $validated = $request->validated();

        $envelopeError = $this->validateDelegatedKeyEnvelope(
            $currentKey,
            ApiKey::TYPE_CLIENT,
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

        return $this->resourceResponse('api_key', ApiKeyResource::transform($updated));
    }

    public function destroy(Request $request, ApiKey $apiKey): JsonResponse
    {
        $this->ensureOwnedClientKey($request, $apiKey);
        $this->ensureTargetKeyWithinDelegationEnvelope($this->apiKey($request), $apiKey, ApiKey::TYPE_CLIENT);

        $this->apiKeyService->delete($apiKey);

        return $this->emptyResponse();
    }

    private function ensureOwnedClientKey(Request $request, ApiKey $apiKey): void
    {
        abort_unless(
            $apiKey->user_id === $request->user()?->id && $apiKey->type === ApiKey::TYPE_CLIENT,
            Response::HTTP_NOT_FOUND,
            'API key not found.',
        );
    }
}
