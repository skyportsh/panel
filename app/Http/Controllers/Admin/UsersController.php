<?php

namespace App\Http\Controllers\Admin;

use App\Http\Controllers\Controller;
use App\Http\Requests\Admin\StoreUserRequest;
use App\Http\Requests\Admin\UpdateUserRequest;
use App\Models\User;
use App\Services\Api\ApiKeyService;
use App\Services\UserDeletionService;
use App\Services\UserSessionService;
use Illuminate\Auth\Events\Verified;
use Illuminate\Http\RedirectResponse;
use Illuminate\Http\Request;
use Illuminate\Support\Facades\Auth;
use Illuminate\Support\Facades\Cookie;
use Illuminate\Support\Facades\Redirect;
use Illuminate\Support\Str;
use Inertia\Inertia;
use Inertia\Response;
use Symfony\Component\HttpFoundation\Response as SymfonyResponse;

class UsersController extends Controller
{
    public function __construct(
        private UserDeletionService $userDeletionService,
        private ApiKeyService $apiKeyService,
        private UserSessionService $userSessions,
    ) {}

    public function index(Request $request): Response
    {
        $users = User::query()
            ->when($request->input('search'), function (
                $query,
                string $search,
            ) {
                $query->where(function ($q) use ($search) {
                    $q->where('name', 'like', "%{$search}%")->orWhere(
                        'email',
                        'like',
                        "%{$search}%",
                    );
                });
            })
            ->when($request->boolean('admin_only'), function ($query) {
                $query->where('is_admin', true);
            })
            ->orderByDesc('updated_at')
            ->paginate(10)
            ->withQueryString();

        return Inertia::render('admin/users', [
            'users' => $users,
            'filters' => [
                'search' => $request->input('search', ''),
                'admin_only' => $request->boolean('admin_only'),
            ],
        ]);
    }

    public function store(StoreUserRequest $request): RedirectResponse
    {
        $user = User::query()->create([
            'name' => $request->validated('name'),
            'email' => $request->validated('email'),
            'password' => $request->validated('password'),
            'is_admin' => $request->boolean('is_admin'),
        ]);

        if ($user->markEmailAsVerified()) {
            event(new Verified($user));
        }

        return Redirect::back()->with('success', 'User created.');
    }

    public function update(
        UpdateUserRequest $request,
        User $user,
    ): RedirectResponse {
        $emailChanged = $request->isChangingEmail();

        $user->fill($request->validated());

        if ($emailChanged) {
            $user->email_verified_at = null;
        }

        $user->save();

        if ($emailChanged) {
            $this->userSessions->revokeAll($user);
            $user->sendEmailVerificationNotification();
        }

        $this->apiKeyService->flushCacheForUser($user);

        return Redirect::back()->with('success', 'User updated.');
    }

    public function suspend(Request $request, User $user): RedirectResponse
    {
        if ($user->is($request->user())) {
            return Redirect::back()->withErrors([
                'suspend' => 'You cannot suspend yourself.',
            ]);
        }

        $user->update(['suspended_at' => now()]);
        $this->apiKeyService->flushCacheForUser($user);

        return Redirect::back()->with('success', "{$user->name} has been suspended.");
    }

    public function unsuspend(User $user): RedirectResponse
    {
        $user->update(['suspended_at' => null]);
        $this->apiKeyService->flushCacheForUser($user);

        return Redirect::back()->with('success', "{$user->name} has been unsuspended.");
    }

    public function impersonate(Request $request, User $user): SymfonyResponse
    {
        if ($request->session()->has('impersonator_id')) {
            return Redirect::back()->withErrors([
                'impersonate' => 'You are already impersonating a user.',
            ]);
        }

        if ($user->is($request->user())) {
            return Redirect::back()->withErrors([
                'impersonate' => 'You cannot impersonate yourself.',
            ]);
        }

        if ($user->is_admin) {
            return Redirect::back()->withErrors([
                'impersonate' => 'You cannot impersonate another administrator.',
            ]);
        }

        if ($user->isSuspended()) {
            return Redirect::back()->withErrors([
                'impersonate' => 'You cannot impersonate a suspended user.',
            ]);
        }

        $impersonatorId = $request->user()->id;

        Cookie::queue(Cookie::forget(Auth::guard('web')->getRecallerName()));

        $request->session()->invalidate();
        Auth::login($user);
        $request->session()->put('impersonator_id', $impersonatorId);
        $request->session()->regenerateToken();

        return Inertia::location(route('home'));
    }

    public function destroy(Request $request, User $user): RedirectResponse
    {
        if ($user->is($request->user())) {
            return Redirect::back()->withErrors([
                'delete' => 'You cannot delete yourself.',
            ]);
        }

        $result = $this->userDeletionService->delete($user);

        $response = Redirect::back()->with('success', "{$user->name} has been deleted.");

        if ($result['remote_failures'] > 0) {
            return $response->with(
                'warning',
                'Some servers owned by this user could not be removed from skyportd automatically. They may still exist on the node until reconciled.',
            );
        }

        return $response;
    }

    public function bulkDestroy(Request $request): RedirectResponse
    {
        $request->validate([
            'ids' => ['required', 'array'],
            'ids.*' => ['required', 'integer', 'exists:users,id'],
        ]);

        $ids = collect($request->input('ids'))
            ->map(static fn (int|string $id): int => (int) $id)
            ->unique()
            ->reject(fn (int $id): bool => $id === $request->user()->id)
            ->values();

        $result = $this->userDeletionService->deleteByIds($ids->all());

        $count = $result['deleted_users'];

        $response = Redirect::back()->with(
            'success',
            "{$count} ".Str::plural('user', $count).' deleted.',
        );

        if ($result['remote_failures'] > 0) {
            return $response->with(
                'warning',
                'Some servers owned by the deleted users could not be removed from skyportd automatically. They may still exist on the node until reconciled.',
            );
        }

        return $response;
    }

    public function stopImpersonating(Request $request): SymfonyResponse
    {
        $adminId = $request->session()->pull('impersonator_id');

        if (! $adminId) {
            return Redirect::route('home');
        }

        $admin = User::query()->find($adminId);

        if (! $admin || ! $admin->is_admin || $admin->isSuspended()) {
            Auth::logoutCurrentDevice();
            $request->session()->invalidate();
            $request->session()->regenerateToken();

            return Inertia::location(route('login'));
        }

        $request->session()->invalidate();
        Auth::login($admin);
        $request->session()->regenerateToken();

        return Inertia::location(route('admin.users.index'));
    }
}
