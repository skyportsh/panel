<?php

namespace App\Services;

use App\Models\Server;
use App\Models\ServerUser;
use App\Models\User;
use App\Support\AuditContext;
use Illuminate\Support\Facades\DB;

class ServerSubuserService
{
    public function __construct(
        private AuditContext $auditContext,
    ) {}

    /**
     * @param  list<string>  $permissions
     * @return array{
     *     error: ?string,
     *     serverUser: ?ServerUser,
     *     outcome: string
     * }
     */
    public function add(Server $server, User $actor, string $email, array $permissions): array
    {
        $normalizedEmail = mb_strtolower(trim($email));
        $uniquePermissions = array_values(array_unique($permissions));

        $result = DB::transaction(function () use ($server, $actor, $normalizedEmail, $uniquePermissions): array {
            $lockedServer = Server::query()->lockForUpdate()->findOrFail($server->id);

            abort_unless(
                $actor->is_admin || $actor->id === $lockedServer->user_id,
                403,
                'Only the server owner or an admin can manage users.',
            );

            $targetUser = User::query()->where('email', $normalizedEmail)->first();

            if ($targetUser !== null && mb_strtolower(trim($targetUser->email)) !== $normalizedEmail) {
                $targetUser = null;
            }

            if ($normalizedEmail === mb_strtolower(trim((string) $actor->email))) {
                return [
                    'error' => 'You cannot add yourself as a subuser.',
                    'outcome' => 'self_rejected',
                    'target_user_id' => $targetUser?->id,
                    'account_matched' => $targetUser !== null,
                    'server_user_id' => null,
                    'serverUser' => null,
                ];
            }

            if ($targetUser !== null && $targetUser->id === $lockedServer->user_id) {
                return [
                    'error' => 'You cannot add the server owner as a subuser.',
                    'outcome' => 'owner_rejected',
                    'target_user_id' => $targetUser->id,
                    'account_matched' => true,
                    'server_user_id' => null,
                    'serverUser' => null,
                ];
            }

            $alreadyListed = ServerUser::query()
                ->where('server_id', $lockedServer->id)
                ->where(function ($query) use ($normalizedEmail, $targetUser): void {
                    $query->where('email', $normalizedEmail);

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
                    'serverUser' => null,
                ];
            }

            $linkedUser = $targetUser?->hasVerifiedEmail() ? $targetUser : null;

            $serverUser = ServerUser::query()->create([
                'server_id' => $lockedServer->id,
                'user_id' => $linkedUser?->id,
                'email' => $normalizedEmail,
                'permissions' => $uniquePermissions,
            ]);

            return [
                'error' => null,
                'outcome' => 'created',
                'target_user_id' => $targetUser?->id,
                'account_matched' => $targetUser !== null,
                'server_user_id' => $serverUser->id,
                'serverUser' => $serverUser,
            ];
        });

        $this->auditContext->put([
            'server_id' => $server->id,
            'server_name' => $server->name,
            'server_user_id' => $result['server_user_id'],
            'target_email' => $normalizedEmail,
            'permissions' => $uniquePermissions,
            'outcome' => $result['outcome'],
            'admin_audit' => [
                'target_user_id' => $result['target_user_id'],
                'account_matched' => $result['account_matched'],
            ],
        ], $result['outcome'] === 'created' ? null : 'Rejected server subuser request');

        return [
            'error' => $result['error'],
            'serverUser' => $result['serverUser'],
            'outcome' => $result['outcome'],
        ];
    }

    /**
     * Attach pending invitations addressed to the user's email once that
     * address has been verified. Invitations are only ever bound to an
     * account that proved ownership of the invited address, so registering
     * (or switching to) an invitee's email cannot claim their access.
     */
    public function linkPendingInvitations(User $user): int
    {
        if (! $user->hasVerifiedEmail()) {
            return 0;
        }

        $email = mb_strtolower(trim((string) $user->email));

        if ($email === '') {
            return 0;
        }

        return DB::transaction(function () use ($user, $email): int {
            $alreadyLinkedServerIds = ServerUser::query()
                ->where('user_id', $user->id)
                ->pluck('server_id');

            $pending = ServerUser::query()
                ->whereNull('user_id')
                ->where('email', $email)
                ->whereNotIn('server_id', $alreadyLinkedServerIds)
                ->whereHas('server', fn ($query) => $query->where('user_id', '!=', $user->id))
                ->lockForUpdate()
                ->get();

            foreach ($pending as $serverUser) {
                $serverUser->update(['user_id' => $user->id]);
            }

            return $pending->count();
        });
    }

    /**
     * @param  list<string>  $permissions
     */
    public function update(Server $server, ServerUser $serverUser, array $permissions): ServerUser
    {
        abort_unless($serverUser->server_id === $server->id, 422, 'This user does not belong to this server.');

        $uniquePermissions = array_values(array_unique($permissions));

        $audit = DB::transaction(function () use ($server, $serverUser, $uniquePermissions): array {
            $locked = ServerUser::query()->with('user:id,email')->lockForUpdate()->findOrFail($serverUser->id);
            abort_unless($locked->server_id === $server->id, 422, 'This user does not belong to this server.');

            $previousPermissions = $locked->expandedPermissions();
            $locked->update(['permissions' => $uniquePermissions]);

            return [
                'serverUser' => $locked,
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
            'permissions' => $uniquePermissions,
            'outcome' => 'updated',
            'admin_audit' => [
                'target_user_id' => $audit['target_user_id'],
                'account_matched' => $audit['account_matched'],
            ],
        ]);

        return $audit['serverUser'];
    }

    public function remove(Server $server, ServerUser $serverUser): void
    {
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
    }
}
