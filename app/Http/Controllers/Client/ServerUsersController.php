<?php

namespace App\Http\Controllers\Client;

use App\Http\Controllers\Client\Concerns\AuthorizesServerAccess;
use App\Http\Controllers\Controller;
use App\Http\Requests\Client\StoreServerUserRequest;
use App\Http\Requests\Client\UpdateServerUserRequest;
use App\Models\Server;
use App\Models\ServerUser;
use App\Services\ServerSubuserService;
use Illuminate\Http\RedirectResponse;
use Illuminate\Http\Request;
use Illuminate\Support\Facades\Redirect;
use Inertia\Inertia;
use Inertia\Response;

class ServerUsersController extends Controller
{
    use AuthorizesServerAccess;

    public function __construct(
        private ServerSubuserService $serverSubuserService,
    ) {}

    public function index(Request $request, Server $server): Response
    {
        $this->authorizeServerAccess($request, $server, ServerUser::PERMISSION_USER_READ);

        $subusers = $server->serverUsers()
            ->with('user:id,email')
            ->orderByDesc('created_at')
            ->get()
            ->map(fn (ServerUser $su): array => [
                'id' => $su->id,
                'email' => $su->effectiveEmail(),
                'permissions' => $su->expandedPermissions(),
                'created_at' => $su->created_at?->toIso8601String(),
            ])
            ->all();

        return Inertia::render('server/users', [
            'server' => [
                'id' => $server->id,
                'name' => $server->name,
                'status' => $server->status,
                'user_id' => $server->user_id,
            ],
            'subusers' => $subusers,
            'permissionGroups' => ServerUser::permissionGroups(),
            'availablePermissions' => ServerUser::availablePermissions(),
            'isOwner' => $request->user()?->id === $server->user_id,
            'canManage' => $this->isOwnerOrAdmin($request, $server),
        ]);
    }

    public function store(StoreServerUserRequest $request, Server $server): RedirectResponse
    {
        $this->authorizeServerAccess($request, $server, ServerUser::PERMISSION_USER_READ);
        $this->authorizeOwnerOrAdmin($request, $server, 'Only the server owner or an admin can manage users.');

        $validated = $request->validated();
        $result = $this->serverSubuserService->add(
            $server,
            $request->user(),
            $validated['email'],
            $validated['permissions'],
        );

        if ($result['error'] !== null) {
            return Redirect::back()->withErrors([
                'email' => $result['error'],
            ]);
        }

        return Redirect::back()->with(
            'success',
            'Subuser permissions saved. If an account matches this email address, access has been granted.',
        );
    }

    public function update(UpdateServerUserRequest $request, Server $server, ServerUser $serverUser): RedirectResponse
    {
        $this->authorizeServerAccess($request, $server, ServerUser::PERMISSION_USER_READ);
        $this->authorizeOwnerOrAdmin($request, $server, 'Only the server owner or an admin can manage users.');

        $this->serverSubuserService->update(
            $server,
            $serverUser,
            $request->validated('permissions'),
        );

        return Redirect::back()->with('success', 'Permissions updated.');
    }

    public function destroy(Request $request, Server $server, ServerUser $serverUser): RedirectResponse
    {
        $this->authorizeServerAccess($request, $server, ServerUser::PERMISSION_USER_READ);
        $this->authorizeOwnerOrAdmin($request, $server, 'Only the server owner or an admin can manage users.');

        $this->serverSubuserService->remove($server, $serverUser);

        return Redirect::back()->with('success', 'User removed from this server.');
    }
}
