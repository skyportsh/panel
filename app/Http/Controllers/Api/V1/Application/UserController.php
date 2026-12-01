<?php

namespace App\Http\Controllers\Api\V1\Application;

use App\Http\Controllers\Api\V1\Concerns\AuthorizesApiServerAccess;
use App\Http\Controllers\Api\V1\Concerns\FormatsApiResponses;
use App\Http\Controllers\Controller;
use App\Http\Requests\Admin\StoreUserRequest;
use App\Http\Resources\Api\V1\UserResource;
use App\Models\User;
use App\Services\Api\ApiKeyService;
use App\Services\UserDeletionService;
use App\Services\UserSessionService;
use Illuminate\Auth\Events\Verified;
use Illuminate\Http\JsonResponse;
use Illuminate\Http\Request;
use Illuminate\Validation\Rule;
use Illuminate\Validation\Rules\Password;
use Symfony\Component\HttpFoundation\Response;

class UserController extends Controller
{
    use AuthorizesApiServerAccess;
    use FormatsApiResponses;

    public function __construct(
        private UserDeletionService $userDeletionService,
        private ApiKeyService $apiKeyService,
        private UserSessionService $userSessions,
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
        $currentKey = $this->apiKey($request);

        if ($request->boolean('is_admin') && ! $currentKey->hasPermission('root.manage_admins')) {
            return $this->errorResponse(
                'PrivilegeEscalationDenied',
                Response::HTTP_FORBIDDEN,
                'Creating an administrator user requires the root.manage_admins permission.',
                'is_admin',
            );
        }

        $user = User::query()->create([
            'name' => $request->validated('name'),
            'email' => mb_strtolower(trim((string) $request->validated('email'))),
            'password' => $request->validated('password'),
            'is_admin' => $request->boolean('is_admin'),
        ]);

        if ($user->markEmailAsVerified()) {
            event(new Verified($user));
        }

        return $this->resourceResponse('user', UserResource::transform($user), Response::HTTP_CREATED);
    }

    public function show(User $user): JsonResponse
    {
        $user->loadCount('servers');

        return $this->resourceResponse('user', UserResource::transform($user));
    }

    public function update(Request $request, User $user): JsonResponse
    {
        $currentKey = $this->apiKey($request);

        if ($user->is_admin && ! $currentKey->hasPermission('root.manage_admins')) {
            return $this->errorResponse(
                'PrivilegeEscalationDenied',
                Response::HTTP_FORBIDDEN,
                'Modifying an administrator account requires the root.manage_admins permission.',
                'user',
            );
        }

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
            && (bool) $validated['is_admin'] !== (bool) $user->is_admin
            && ! $currentKey->hasPermission('root.manage_admins')
        ) {
            return $this->errorResponse(
                'PrivilegeEscalationDenied',
                Response::HTTP_FORBIDDEN,
                'Changing administrator privileges requires the root.manage_admins permission.',
                'is_admin',
            );
        }

        if (array_key_exists('password', $validated) && ! $currentKey->hasPermission('root.manage_passwords')) {
            return $this->errorResponse(
                'PrivilegeEscalationDenied',
                Response::HTTP_FORBIDDEN,
                'Resetting user passwords via the API requires the root.manage_passwords permission.',
                'password',
            );
        }

        $emailChanged = array_key_exists('email', $validated)
            && mb_strtolower((string) $validated['email']) !== mb_strtolower((string) $user->email);

        if ($emailChanged && ! $currentKey->hasPermission('root.manage_passwords')) {
            return $this->errorResponse(
                'PrivilegeEscalationDenied',
                Response::HTTP_FORBIDDEN,
                'Changing a user email address via the API requires the root.manage_passwords permission.',
                'email',
            );
        }

        if ($user->is_admin && ($emailChanged || array_key_exists('password', $validated))) {
            return $this->errorResponse(
                'PrivilegeEscalationDenied',
                Response::HTTP_FORBIDDEN,
                'Administrator email addresses and passwords can only be changed by that administrator from their account settings.',
                $emailChanged ? 'email' : 'password',
            );
        }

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

        $passwordUpdated = array_key_exists('password', $validated);

        $user->update($validated);

        if ($emailChanged) {
            $user->email_verified_at = null;
        }

        if ($passwordUpdated || $emailChanged) {
            $user->save();
            $this->userSessions->revokeAll($user);
        }

        $this->apiKeyService->flushCacheForUser($user);

        return $this->resourceResponse('user', UserResource::transform($user->fresh() ?? $user));
    }

    public function suspend(Request $request, User $user): JsonResponse
    {
        if ($user->is_admin && ! $this->apiKey($request)->hasPermission('root.manage_admins')) {
            return $this->errorResponse(
                'PrivilegeEscalationDenied',
                Response::HTTP_FORBIDDEN,
                'Suspending an administrator account requires the root.manage_admins permission.',
                'user',
            );
        }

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

    public function unsuspend(Request $request, User $user): JsonResponse
    {
        if ($user->is_admin && ! $this->apiKey($request)->hasPermission('root.manage_admins')) {
            return $this->errorResponse(
                'PrivilegeEscalationDenied',
                Response::HTTP_FORBIDDEN,
                'Unsuspending an administrator account requires the root.manage_admins permission.',
                'user',
            );
        }

        $user->update(['suspended_at' => null]);
        $this->apiKeyService->flushCacheForUser($user);

        return $this->resourceResponse('user', UserResource::transform($user->fresh() ?? $user));
    }

    public function destroy(Request $request, User $user): JsonResponse
    {
        if ($user->is_admin && ! $this->apiKey($request)->hasPermission('root.manage_admins')) {
            return $this->errorResponse(
                'PrivilegeEscalationDenied',
                Response::HTTP_FORBIDDEN,
                'Deleting an administrator account requires the root.manage_admins permission.',
                'user',
            );
        }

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

        if (
            $ids->isNotEmpty()
            && ! $this->apiKey($request)->hasPermission('root.manage_admins')
            && User::query()->whereIn('id', $ids->all())->where('is_admin', true)->exists()
        ) {
            return $this->errorResponse(
                'PrivilegeEscalationDenied',
                Response::HTTP_FORBIDDEN,
                'Deleting administrator accounts requires the root.manage_admins permission.',
                'ids',
            );
        }

        $result = $this->userDeletionService->deleteByIds($ids->all());

        return $this->resourceResponse('bulk_user_deletion', $result);
    }
}
