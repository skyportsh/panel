<?php

namespace App\Http\Controllers\Client;

use App\Http\Controllers\Client\Concerns\AuthorizesServerAccess;
use App\Http\Controllers\Controller;
use App\Http\Requests\Client\StoreServerUserRequest;
use App\Http\Requests\Client\UpdateServerUserRequest;
use App\Models\Server;
use App\Models\ServerUser;
use App\Models\User;
use App\Support\AuditContext;
use Illuminate\Http\RedirectResponse;
use Illuminate\Http\Request;
use Illuminate\Support\Facades\DB;
use Illuminate\Support\Facades\Redirect;
use Inertia\Inertia;
use Inertia\Response;

class ServerUsersController extends Controller
{
    use AuthorizesServerAccess;

    public function __construct(
        private AuditContext $auditContext,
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
        $email = $validated['email'];
        $permissions = array_values(array_unique($validated['permissions']));

        $result = DB::transaction(function () use ($request, $server, $email, $permissions): array {
            $lockedServer = Server::query()->lockForUpdate()->findOrFail($server->id);
            $this->authorizeOwnerOrAdmin($request, $lockedServer, 'Only the server owner or an admin can manage users.');

            $targetUser = User::query()->where('email', $email)->first();

            if ($targetUser !== null && mb_strtolower(trim($targetUser->email)) !== $email) {
                $targetUser = null;
            }

            if ($email === mb_strtolower(trim((string) $request->user()?->email))) {
                return [
                    'error' => 'You cannot add yourself as a subuser.',
                    'outcome' => 'self_rejected',
                    'target_user_id' => $targetUser?->id,
                    'account_matched' => $targetUser !== null,
                    'server_user_id' => null,
                ];
            }

            if ($targetUser !== null && $targetUser->id === $lockedServer->user_id) {
                return [
                    'error' => 'You cannot add the server owner as a subuser.',
                    'outcome' => 'owner_rejected',
                    'target_user_id' => $targetUser->id,
                    'account_matched' => true,
                    'server_user_id' => null,
                ];
            }

            $alreadyListed = ServerUser::query()
                ->where('server_id', $lockedServer->id)
                ->where(function ($query) use ($email, $targetUser): void {
                    $query->where('email', $email);

                    if ($targetUser !== null) {
                        $query->orWhere('user_id', $targetUser->id);
                    }
                })
                ->exists();

            if ($alreadyListed) {
                return [
                    'error' => 'This email address has already been added to this server.',
                    'outcome' => 'duplicate_rejected',
                    'target_user_id' => $targetUser?->id,
                    'account_matched' => $targetUser !== null,
                    'server_user_id' => null,
                ];
            }

            $serverUser = ServerUser::query()->create([
                'server_id' => $lockedServer->id,
                'user_id' => $targetUser?->id,
                'email' => $email,
                'permissions' => $permissions,
            ]);

            return [
                'error' => null,
                'outcome' => 'created',
                'target_user_id' => $targetUser?->id,
                'account_matched' => $targetUser !== null,
                'server_user_id' => $serverUser->id,
            ];
        });

        $this->auditContext->put([
            'server_id' => $server->id,
            'server_name' => $server->name,
            'server_user_id' => $result['server_user_id'],
            'target_email' => $email,
            'permissions' => $permissions,
            'outcome' => $result['outcome'],
            'admin_audit' => [
                'target_user_id' => $result['target_user_id'],
                'account_matched' => $result['account_matched'],
            ],
        ], $result['outcome'] === 'created' ? null : 'Rejected server subuser request');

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

        abort_unless($serverUser->server_id === $server->id, 422, 'This user does not belong to this server.');

        $validated = $request->validated();
        $permissions = array_values(array_unique($validated['permissions']));

        $audit = DB::transaction(function () use ($server, $serverUser, $permissions): array {
            $locked = ServerUser::query()->with('user:id,email')->lockForUpdate()->findOrFail($serverUser->id);
            abort_unless($locked->server_id === $server->id, 422, 'This user does not belong to this server.');

            $previousPermissions = $locked->expandedPermissions();
            $locked->update(['permissions' => $permissions]);

            return [
                'server_user_id' => $locked->id,
                'target_email' => $locked->effectiveEmail(),
                'previous_permissions' => $previousPermissions,
                'target_user_id' => $locked->user_id,
                'account_matched' => $locked->user_id !== null,
            ];
        });

        $this->auditContext->put([
            'server_id' => $server->id,
            'server_name' => $server->name,
            'server_user_id' => $audit['server_user_id'],
            'target_email' => $audit['target_email'],
            'previous_permissions' => $audit['previous_permissions'],
            'permissions' => $permissions,
            'outcome' => 'updated',
            'admin_audit' => [
                'target_user_id' => $audit['target_user_id'],
                'account_matched' => $audit['account_matched'],
            ],
        ]);

        return Redirect::back()->with('success', 'Permissions updated.');
    }

    public function destroy(Request $request, Server $server, ServerUser $serverUser): RedirectResponse
    {
        $this->authorizeServerAccess($request, $server, ServerUser::PERMISSION_USER_READ);
        $this->authorizeOwnerOrAdmin($request, $server, 'Only the server owner or an admin can manage users.');

        abort_unless($serverUser->server_id === $server->id, 422, 'This user does not belong to this server.');

        $serverUser->loadMissing('user:id,email');
        $targetEmail = $serverUser->effectiveEmail();
        $targetUserId = $serverUser->user_id;
        $removedPermissions = $serverUser->expandedPermissions();
        $serverUserId = $serverUser->id;

        $serverUser->delete();

        $this->auditContext->put([
            'server_id' => $server->id,
            'server_name' => $server->name,
            'server_user_id' => $serverUserId,
            'target_email' => $targetEmail,
            'removed_permissions' => $removedPermissions,
            'outcome' => 'removed',
            'admin_audit' => [
                'target_user_id' => $targetUserId,
                'account_matched' => $targetUserId !== null,
            ],
        ]);

        return Redirect::back()->with('success', 'User removed from this server.');
    }
}
