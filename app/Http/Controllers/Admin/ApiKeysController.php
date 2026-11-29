<?php

namespace App\Http\Controllers\Admin;

use App\Http\Controllers\Controller;
use App\Http\Requests\ApiKeys\StoreApiKeyRequest;
use App\Http\Requests\ApiKeys\UpdateApiKeyRequest;
use App\Http\Resources\Api\V1\ApiKeyResource;
use App\Models\ApiKey;
use App\Models\User;
use App\Services\Api\ApiKeyService;
use App\Services\Api\ApiPermissionRegistry;
use Illuminate\Http\RedirectResponse;
use Illuminate\Http\Request;
use Illuminate\Support\Facades\Redirect;
use Illuminate\Support\Str;
use Inertia\Inertia;
use Inertia\Response;

class ApiKeysController extends Controller
{
    public function __construct(
        private ApiKeyService $apiKeyService,
        private ApiPermissionRegistry $permissionRegistry,
    ) {}

    public function index(Request $request): Response
    {
        $search = $request->string('search')->value();
        $type = $request->string('type')->value();

        $apiKeys = ApiKey::query()
            ->with('user:id,name,email,is_admin')
            ->when($type !== '' && in_array($type, [ApiKey::TYPE_CLIENT, ApiKey::TYPE_APPLICATION], true), fn ($q) => $q->where('type', $type))
            ->when($search !== '', function ($q) use ($search): void {
                $q->where(function ($sub) use ($search): void {
                    $sub->where('name', 'like', "%{$search}%")
                        ->orWhere('identifier', 'like', "%{$search}%")
                        ->orWhereHas(
                            'user',
                            fn ($userQuery) => $userQuery
                                ->where('name', 'like', "%{$search}%")
                                ->orWhere('email', 'like', "%{$search}%"),
                        );
                });
            })
            ->orderByDesc('created_at')
            ->paginate(10)
            ->through(fn (ApiKey $key): array => ApiKeyResource::transform($key))
            ->withQueryString();

        return Inertia::render('admin/api-keys', [
            'apiKeys' => $apiKeys,
            'filters' => [
                'search' => $search,
                'type' => $type,
            ],
            'permissionGroups' => $this->permissionRegistry->applicationPermissionGroups(),
            'availablePermissions' => $this->permissionRegistry->availablePermissionsForType(ApiKey::TYPE_APPLICATION),
            'clientPermissionGroups' => $this->permissionRegistry->clientPermissionGroups(),
            'rateLimitDefaults' => [
                'default' => (int) config('api.rate_limits.application', 300),
                'max' => (int) config('api.rate_limits.max_custom', 2000),
            ],
            'newToken' => $request->session()->get('new_admin_api_key_token'),
            'newTokenName' => $request->session()->get('new_admin_api_key_name'),
        ]);
    }

    public function store(StoreApiKeyRequest $request): RedirectResponse
    {
        /** @var User $user */
        $user = $request->user();
        $created = $this->apiKeyService->create($user, ApiKey::TYPE_APPLICATION, $request->validated());

        return Redirect::back()
            ->with('success', 'Application API key created. Copy your secret token now — it will not be shown again.')
            ->with('new_admin_api_key_token', $created['plainTextToken'])
            ->with('new_admin_api_key_name', $created['apiKey']->name);
    }

    public function update(UpdateApiKeyRequest $request, ApiKey $apiKey): RedirectResponse
    {
        $this->apiKeyService->update($apiKey, $request->validated());

        return Redirect::back()->with('success', 'API key updated.');
    }

    public function destroy(ApiKey $apiKey): RedirectResponse
    {
        $this->apiKeyService->delete($apiKey);

        return Redirect::back()->with('success', 'API key deleted.');
    }

    public function bulkDestroy(Request $request): RedirectResponse
    {
        $validated = $request->validate([
            'ids' => ['required', 'array', 'min:1'],
            'ids.*' => ['required', 'integer', 'exists:api_keys,id'],
        ]);

        $count = $this->apiKeyService->bulkDelete($validated['ids']);

        return Redirect::back()->with(
            'success',
            $count.' '.Str::plural('API key', $count).' deleted.',
        );
    }
}
