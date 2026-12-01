<?php

namespace App\Http\Controllers\Settings;

use App\Http\Controllers\Controller;
use App\Http\Requests\ApiKeys\StoreApiKeyRequest;
use App\Http\Requests\ApiKeys\UpdateApiKeyRequest;
use App\Http\Resources\Api\V1\ApiKeyResource;
use App\Models\ApiKey;
use App\Models\Server;
use App\Models\User;
use App\Services\Api\ApiKeyService;
use App\Services\Api\ApiPermissionRegistry;
use Closure;
use Illuminate\Http\RedirectResponse;
use Illuminate\Http\Request;
use Illuminate\Routing\Controllers\HasMiddleware;
use Illuminate\Routing\Controllers\Middleware;
use Illuminate\Support\Facades\Redirect;
use Inertia\Inertia;
use Inertia\Response;

class ApiKeysController extends Controller implements HasMiddleware
{
    public function __construct(
        private ApiKeyService $apiKeyService,
        private ApiPermissionRegistry $permissionRegistry,
    ) {}

    /**
     * Minting or re-scoping a client API key yields a durable credential
     * that outlives the browser session, so it is refused while an admin
     * is impersonating the account and requires a fresh password
     * confirmation.
     *
     * @return array<int, Middleware>
     */
    public static function middleware(): array
    {
        return [
            new Middleware(static function (Request $request, Closure $next): mixed {
                if ($request->session()->has('impersonator_id')) {
                    $message = 'API keys cannot be created or changed while impersonating another user.';

                    return Redirect::back()
                        ->with('warning', $message)
                        ->withErrors(['api_key' => $message]);
                }

                return $next($request);
            }, only: ['store', 'update']),
            new Middleware('password.confirm', only: ['store', 'update']),
        ];
    }

    public function index(Request $request): Response
    {
        /** @var User $user */
        $user = $request->user();

        $keys = $user->apiKeys()
            ->where('type', ApiKey::TYPE_CLIENT)
            ->orderByDesc('created_at')
            ->get()
            ->map(fn (ApiKey $key): array => ApiKeyResource::transform($key))
            ->all();

        $servers = Server::query()
            ->when(
                ! $user->is_admin,
                fn ($query) => $query->where(function ($sub) use ($user): void {
                    $sub->where('user_id', $user->id)
                        ->orWhereHas('serverUsers', fn ($su) => $su->where('user_id', $user->id));
                }),
            )
            ->orderBy('name')
            ->get(['id', 'name', 'status'])
            ->map(fn (Server $server): array => [
                'id' => $server->id,
                'name' => $server->name,
                'status' => $server->status,
            ])
            ->all();

        return Inertia::render('settings/api-keys', [
            'apiKeys' => $keys,
            'permissionGroups' => $this->permissionRegistry->clientPermissionGroups(),
            'availablePermissions' => $this->permissionRegistry->availablePermissionsForType(ApiKey::TYPE_CLIENT),
            'accessibleServers' => $servers,
            'rateLimitDefaults' => [
                'default' => (int) config('api.rate_limits.client', 120),
                'max' => (int) config('api.rate_limits.max_custom', 2000),
            ],
            'newToken' => $request->session()->get('new_api_key_token'),
            'newTokenName' => $request->session()->get('new_api_key_name'),
        ]);
    }

    public function store(StoreApiKeyRequest $request): RedirectResponse
    {
        /** @var User $user */
        $user = $request->user();
        $maxKeys = (int) config('api.limits.max_keys_per_user', 50);

        if ($user->apiKeys()->where('type', ApiKey::TYPE_CLIENT)->count() >= $maxKeys) {
            return Redirect::back()->withErrors([
                'name' => "You have reached the maximum limit of {$maxKeys} Client API keys.",
            ]);
        }

        $created = $this->apiKeyService->create($user, ApiKey::TYPE_CLIENT, $request->validated());

        return Redirect::back()
            ->with('success', 'API key created. Copy your secret token now — it will not be shown again.')
            ->with('new_api_key_token', $created['plainTextToken'])
            ->with('new_api_key_name', $created['apiKey']->name);
    }

    public function update(UpdateApiKeyRequest $request, ApiKey $apiKey): RedirectResponse
    {
        abort_unless(
            $apiKey->user_id === $request->user()?->id && $apiKey->type === ApiKey::TYPE_CLIENT,
            404,
        );

        $this->apiKeyService->update($apiKey, $request->validated());

        return Redirect::back()->with('success', 'API key updated.');
    }

    public function destroy(Request $request, ApiKey $apiKey): RedirectResponse
    {
        abort_unless(
            $apiKey->user_id === $request->user()?->id && $apiKey->type === ApiKey::TYPE_CLIENT,
            404,
        );

        $this->apiKeyService->delete($apiKey);

        return Redirect::back()->with('success', 'API key deleted.');
    }
}
