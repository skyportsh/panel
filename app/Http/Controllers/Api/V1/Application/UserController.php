<?php

namespace App\Http\Controllers\Api\V1\Application;

use App\Http\Controllers\Api\V1\Concerns\FormatsApiResponses;
use App\Http\Controllers\Controller;
use App\Http\Requests\Admin\StoreUserRequest;
use App\Http\Resources\Api\V1\UserResource;
use App\Models\User;
use App\Services\Api\ApiKeyService;
use App\Services\UserDeletionService;
use Illuminate\Http\JsonResponse;
use Illuminate\Http\Request;
use Illuminate\Validation\Rule;
use Illuminate\Validation\Rules\Password;
use Symfony\Component\HttpFoundation\Response;

class UserController extends Controller
{
    use FormatsApiResponses;

    public function __construct(
        private UserDeletionService $userDeletionService,
        private ApiKeyService $apiKeyService,
    ) {}

    public function index(Request $request): JsonResponse
    {
        $includes = $this->requestedIncludes($request, ['api_keys']);
        $with = in_array('api_keys', $includes, true)
            ? ['apiKeys:id,user_id,type,identifier,name,revoked_at,expires_at,last_used_at']
            : [];

        $query = User::query()
            ->with($with)
            ->withCount(['servers', 'apiKeys'])
            ->when($request->filled('search'), function ($q) use ($request): void {
                $search = $request->string('search')->value();
                $q->where(function ($inner) use ($search): void {
                    $inner->where('name', 'like', "%{$search}%")
                        ->orWhere('email', 'like', "%{$search}%");
                });
            })
            ->when($request->boolean('admin_only'), fn ($q) => $q->where('is_admin', true))
            ->when($request->boolean('suspended'), fn ($q) => $q->whereNotNull('suspended_at'))
            ->orderBy('id');

        return $this->collectionResponse(
            $this->paginateQuery($query, $request),
            'user',
            fn (User $user): array => UserResource::transform($user),
        );
    }

    public function store(StoreUserRequest $request): JsonResponse
    {
        $user = User::query()->create([
            'name' => $request->validated('name'),
            'email' => mb_strtolower(trim((string) $request->validated('email'))),
            'password' => $request->validated('password'),
            'is_admin' => $request->boolean('is_admin'),
        ]);

        return $this->resourceResponse('user', UserResource::transform($user), Response::HTTP_CREATED);
    }

    public function show(User $user): JsonResponse
    {
        $user->loadCount('servers');

        return $this->resourceResponse('user', UserResource::transform($user));
    }

    public function update(Request $request, User $user): JsonResponse
    {
        if ($request->has('email') && is_string($request->input('email'))) {
            $request->merge(['email' => mb_strtolower(trim($request->input('email')))]);
        }

        $validated = $request->validate([
            'name' => ['sometimes', 'required', 'string', 'max:255'],
            'email' => [
                'sometimes',
                'required',
                'email',
                'max:255',
                Rule::unique('users', 'email')->ignore($user->id),
            ],
            'password' => ['sometimes', 'required', 'string', Password::default()],
            'is_admin' => ['sometimes', 'boolean'],
        ]);

        if (
            array_key_exists('is_admin', $validated)
            && ! (bool) $validated['is_admin']
            && $user->is($request->user())
        ) {
            return $this->errorResponse(
                'SelfActionForbidden',
                Response::HTTP_UNPROCESSABLE_ENTITY,
                'You cannot revoke your own administrator privileges.',
                'is_admin',
            );
        }

        $user->update($validated);
        $this->apiKeyService->flushCacheForUser($user);

        return $this->resourceResponse('user', UserResource::transform($user->fresh() ?? $user));
    }

    public function suspend(Request $request, User $user): JsonResponse
    {
        if ($user->is($request->user())) {
            return $this->errorResponse(
                'SelfActionForbidden',
                Response::HTTP_UNPROCESSABLE_ENTITY,
                'You cannot suspend yourself.',
                'user',
            );
        }

        $user->update(['suspended_at' => now()]);
        $this->apiKeyService->flushCacheForUser($user);

        return $this->resourceResponse('user', UserResource::transform($user->fresh() ?? $user));
    }

    public function unsuspend(User $user): JsonResponse
    {
        $user->update(['suspended_at' => null]);
        $this->apiKeyService->flushCacheForUser($user);

        return $this->resourceResponse('user', UserResource::transform($user->fresh() ?? $user));
    }

    public function destroy(Request $request, User $user): JsonResponse
    {
        if ($user->is($request->user())) {
            return $this->errorResponse(
                'SelfActionForbidden',
                Response::HTTP_UNPROCESSABLE_ENTITY,
                'You cannot delete yourself.',
                'user',
            );
        }

        $result = $this->userDeletionService->delete($user);

        if ($result['remote_failures'] > 0) {
            return $this->resourceResponse('user_deletion', [
                'deleted' => true,
                'deleted_servers' => $result['deleted_servers'],
                'remote_failures' => $result['remote_failures'],
                'warning' => 'Some servers owned by this user could not be removed from skyportd automatically.',
            ]);
        }

        return $this->emptyResponse();
    }

    public function bulkDestroy(Request $request): JsonResponse
    {
        $maxBulk = (int) config('api.limits.max_bulk_items', 100);
        $validated = $request->validate([
            'ids' => ['required', 'array', 'min:1', "max:{$maxBulk}"],
            'ids.*' => ['required', 'integer', 'exists:users,id'],
        ]);

        $ids = collect($validated['ids'])
            ->map(static fn (int|string $id): int => (int) $id)
            ->unique()
            ->reject(fn (int $id): bool => $id === $request->user()?->id)
            ->values();

        $result = $this->userDeletionService->deleteByIds($ids->all());

        return $this->resourceResponse('bulk_user_deletion', $result);
    }
}
