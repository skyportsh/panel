<?php

use App\Models\Allocation;
use App\Models\Cargo;
use App\Models\Location;
use App\Models\Node;
use App\Models\NodeCredential;
use App\Models\Server;
use App\Models\ServerUser;
use App\Models\User;
use App\Models\UserActivity;
use Illuminate\Auth\Notifications\VerifyEmail;
use Illuminate\Support\Facades\Notification;
use Illuminate\Support\Facades\URL;
use Inertia\Testing\AssertableInertia as Assert;

use function Pest\Laravel\actingAs;
use function Pest\Laravel\delete;
use function Pest\Laravel\get;
use function Pest\Laravel\patch;
use function Pest\Laravel\post;

function serverUsersTestDependencies(): array
{
    $location = Location::factory()->create();
    $node = Node::factory()->create([
        'daemon_port' => 2800,
        'fqdn' => 'node.example.com',
        'location_id' => $location->id,
        'use_ssl' => true,
    ]);
    $cargo = Cargo::factory()->create();

    NodeCredential::factory()->create([
        'daemon_callback_token' => 'callback-token',
        'node_id' => $node->id,
    ]);

    $user = User::factory()->create();
    $allocation = Allocation::factory()->create(['node_id' => $node->id]);

    $server = Server::factory()->create([
        'allocation_id' => $allocation->id,
        'cargo_id' => $cargo->id,
        'name' => 'Alpha',
        'node_id' => $node->id,
        'status' => 'running',
        'user_id' => $user->id,
    ]);

    return [
        'server' => $server,
        'user' => $user,
    ];
}

test('server owner can view the users page with granular permission groups', function () {
    $deps = serverUsersTestDependencies();

    actingAs($deps['user']);

    get("/server/{$deps['server']->id}/users")
        ->assertOk()
        ->assertInertia(fn (Assert $page) => $page
            ->component('server/users')
            ->where('isOwner', true)
            ->where('canManage', true)
            ->has('subusers', 0)
            ->has('permissionGroups', count(ServerUser::permissionGroups()))
            ->has('availablePermissions', count(ServerUser::availablePermissions())));
});

test('other users cannot view the users page', function () {
    $deps = serverUsersTestDependencies();

    actingAs(User::factory()->create());

    get("/server/{$deps['server']->id}/users")->assertForbidden();
});

test('subuser with user read permission can view the users page without user identity leakage', function () {
    $deps = serverUsersTestDependencies();
    $subuser = User::factory()->create([
        'name' => 'Hidden Real Name',
        'email' => 'subuser@example.com',
    ]);

    ServerUser::factory()->create([
        'server_id' => $deps['server']->id,
        'user_id' => $subuser->id,
        'email' => 'subuser@example.com',
        'permissions' => [ServerUser::PERMISSION_CONTROL_CONSOLE, ServerUser::PERMISSION_USER_READ],
    ]);

    actingAs($subuser);

    get("/server/{$deps['server']->id}/users")
        ->assertOk()
        ->assertInertia(fn (Assert $page) => $page
            ->where('canManage', false)
            ->has('subusers', 1)
            ->where('subusers.0.email', 'subuser@example.com')
            ->missing('subusers.0.user')
            ->missing('subusers.0.user_id'));
});

test('server owner can add an existing subuser with granular permissions', function () {
    $deps = serverUsersTestDependencies();
    $newUser = User::factory()->create([
        'name' => 'Secret Member Name',
        'email' => 'new@example.com',
    ]);

    actingAs($deps['user']);

    $response = post("/server/{$deps['server']->id}/users", [
        'email' => '  NEW@example.com ',
        'permissions' => [ServerUser::PERMISSION_CONTROL_CONSOLE, ServerUser::PERMISSION_FILE_READ],
    ]);

    $response
        ->assertRedirect()
        ->assertSessionHas('success', 'Subuser permissions saved. If an account matches this email address, access has been granted.');

    expect(session('success'))->not->toContain('Secret Member Name');

    $su = ServerUser::query()
        ->where('server_id', $deps['server']->id)
        ->where('user_id', $newUser->id)
        ->first();

    expect($su)->not->toBeNull();
    expect($su->email)->toBe('new@example.com');
    expect($su->permissionList())->toBe([ServerUser::PERMISSION_CONTROL_CONSOLE, ServerUser::PERMISSION_FILE_READ]);
});

test('adding an unknown email does not reveal whether the user exists', function () {
    $deps = serverUsersTestDependencies();
    $existing = User::factory()->create([
        'name' => 'Existing Person',
        'email' => 'existing-person@example.com',
    ]);

    actingAs($deps['user']);

    $existingResponse = post("/server/{$deps['server']->id}/users", [
        'email' => 'existing-person@example.com',
        'permissions' => [ServerUser::PERMISSION_CONTROL_CONSOLE],
    ]);

    $unknownResponse = post("/server/{$deps['server']->id}/users", [
        'email' => 'nonexistent@example.com',
        'permissions' => [ServerUser::PERMISSION_CONTROL_CONSOLE],
    ]);

    $existingResponse->assertRedirect()->assertSessionHasNoErrors();
    $unknownResponse->assertRedirect()->assertSessionHasNoErrors();

    expect($unknownResponse->getSession()->get('success'))
        ->toBe($existingResponse->getSession()->get('success'));

    $unknownRow = ServerUser::query()
        ->where('server_id', $deps['server']->id)
        ->where('email', 'nonexistent@example.com')
        ->first();

    expect($unknownRow)->not->toBeNull();
    expect($unknownRow?->user_id)->toBeNull();

    // Both cards look identical in Inertia props (only email + permissions, no name or match status)
    get("/server/{$deps['server']->id}/users")
        ->assertOk()
        ->assertInertia(fn (Assert $page) => $page
            ->has('subusers', 2)
            ->where('subusers.0.permissions', [ServerUser::PERMISSION_CONTROL_CONSOLE])
            ->where('subusers.1.permissions', [ServerUser::PERMISSION_CONTROL_CONSOLE])
            ->missing('subusers.0.user')
            ->missing('subusers.1.user')
            ->missing('subusers.0.account_matched')
            ->missing('subusers.1.account_matched'));

    // Self-service activity log does not expose target_user_id or account_matched either
    get('/settings/activity')
        ->assertOk()
        ->assertInertia(fn (Assert $page) => $page
            ->has('activities', 2)
            ->missing('activities.0.context.admin_audit')
            ->missing('activities.0.context.account_matched')
            ->missing('activities.0.context.target_user_id'));

    // Existing user still works normally
    expect(ServerUser::query()->where('server_id', $deps['server']->id)->where('user_id', $existing->id)->exists())->toBeTrue();
});

test('unmatched subuser invite is not claimed by unverified registration', function () {
    $deps = serverUsersTestDependencies();

    actingAs($deps['user']);

    post("/server/{$deps['server']->id}/users", [
        'email' => 'future@example.com',
        'permissions' => [ServerUser::PERMISSION_CONTROL_CONSOLE],
    ])->assertRedirect();

    $squatter = User::factory()->create([
        'email' => 'future@example.com',
        'email_verified_at' => null,
    ]);

    actingAs($squatter);

    get("/server/{$deps['server']->id}/console")->assertForbidden();
});

test('inviting an existing unverified account leaves the invitation pending', function () {
    $deps = serverUsersTestDependencies();
    $squatter = User::factory()->unverified()->create(['email' => 'victim@example.com']);

    actingAs($deps['user']);

    post("/server/{$deps['server']->id}/users", [
        'email' => 'victim@example.com',
        'permissions' => [ServerUser::PERMISSION_CONTROL_CONSOLE],
    ])->assertSessionHasNoErrors();

    $row = ServerUser::query()->where('server_id', $deps['server']->id)->where('email', 'victim@example.com')->first();

    expect($row)->not->toBeNull()
        ->and($row->user_id)->toBeNull();

    actingAs($squatter);

    get("/server/{$deps['server']->id}/console")->assertForbidden();
});

test('pending invitations are linked once the invited address is verified', function () {
    $deps = serverUsersTestDependencies();

    actingAs($deps['user']);

    post("/server/{$deps['server']->id}/users", [
        'email' => 'future@example.com',
        'permissions' => [ServerUser::PERMISSION_CONTROL_CONSOLE],
    ])->assertSessionHasNoErrors();

    $invitee = User::factory()->unverified()->create(['email' => 'future@example.com']);

    $verificationUrl = URL::temporarySignedRoute(
        'verification.verify',
        now()->addMinutes(60),
        ['id' => $invitee->id, 'hash' => sha1($invitee->email)],
    );

    actingAs($invitee);

    get($verificationUrl)->assertRedirect();

    expect($invitee->fresh()->hasVerifiedEmail())->toBeTrue()
        ->and(ServerUser::query()->where('server_id', $deps['server']->id)->where('user_id', $invitee->id)->exists())->toBeTrue();

    get("/server/{$deps['server']->id}/console")->assertOk();
});

test('changing your email to an invited address does not claim the invitation until verified', function () {
    Notification::fake();

    $deps = serverUsersTestDependencies();
    $attacker = User::factory()->create(['email' => 'attacker@example.com']);

    actingAs($deps['user']);

    post("/server/{$deps['server']->id}/users", [
        'email' => 'victim@example.com',
        'permissions' => [ServerUser::PERMISSION_CONTROL_CONSOLE],
    ])->assertSessionHasNoErrors();

    actingAs($attacker);

    patch(route('profile.update'), [
        'name' => $attacker->name,
        'email' => 'victim@example.com',
        'current_password' => 'password',
    ])->assertSessionHasNoErrors();

    $attacker->refresh();

    expect($attacker->email)->toBe('victim@example.com')
        ->and($attacker->hasVerifiedEmail())->toBeFalse()
        ->and(ServerUser::query()->where('user_id', $attacker->id)->exists())->toBeFalse();

    Notification::assertSentTo($attacker, VerifyEmail::class);

    get("/server/{$deps['server']->id}/console")->assertForbidden();
});

test('cannot add yourself as a subuser', function () {
    $deps = serverUsersTestDependencies();

    actingAs($deps['user']);

    post("/server/{$deps['server']->id}/users", [
        'email' => $deps['user']->email,
        'permissions' => [ServerUser::PERMISSION_CONTROL_CONSOLE],
    ])->assertSessionHasErrors('email');
});

test('cannot add the same email twice to the same server', function () {
    $deps = serverUsersTestDependencies();

    actingAs($deps['user']);

    post("/server/{$deps['server']->id}/users", [
        'email' => 'duplicate@example.com',
        'permissions' => [ServerUser::PERMISSION_CONTROL_CONSOLE],
    ])->assertSessionHasNoErrors();

    post("/server/{$deps['server']->id}/users", [
        'email' => 'duplicate@example.com',
        'permissions' => [ServerUser::PERMISSION_FILE_READ],
    ])->assertSessionHasErrors('email');
});

test('server owner can update permissions and remove both linked and unlinked subusers', function () {
    $deps = serverUsersTestDependencies();

    actingAs($deps['user']);

    post("/server/{$deps['server']->id}/users", [
        'email' => 'ghost@example.com',
        'permissions' => [ServerUser::PERMISSION_CONTROL_CONSOLE],
    ])->assertRedirect();

    $su = ServerUser::query()
        ->where('server_id', $deps['server']->id)
        ->where('email', 'ghost@example.com')
        ->firstOrFail();

    patch("/server/{$deps['server']->id}/users/{$su->id}", [
        'permissions' => [
            ServerUser::PERMISSION_CONTROL_CONSOLE,
            ServerUser::PERMISSION_FILE_READ,
            ServerUser::PERMISSION_CONTROL_START,
        ],
    ])
        ->assertRedirect()
        ->assertSessionHas('success', 'Permissions updated.');

    $su->refresh();
    expect($su->permissionList())->toBe([
        ServerUser::PERMISSION_CONTROL_CONSOLE,
        ServerUser::PERMISSION_FILE_READ,
        ServerUser::PERMISSION_CONTROL_START,
    ]);

    delete("/server/{$deps['server']->id}/users/{$su->id}")
        ->assertRedirect()
        ->assertSessionHas('success', 'User removed from this server.');

    expect(ServerUser::query()->find($su->id))->toBeNull();
});

test('admin can add subusers to any server', function () {
    $deps = serverUsersTestDependencies();
    $admin = User::factory()->create(['is_admin' => true]);
    $newUser = User::factory()->create(['email' => 'admin-added@example.com']);

    actingAs($admin);

    post("/server/{$deps['server']->id}/users", [
        'email' => 'admin-added@example.com',
        'permissions' => [ServerUser::PERMISSION_CONTROL_CONSOLE],
    ])
        ->assertRedirect()
        ->assertSessionHas('success');

    expect(ServerUser::query()
        ->where('server_id', $deps['server']->id)
        ->where('user_id', $newUser->id)
        ->exists())->toBeTrue();

    get("/server/{$deps['server']->id}/users")
        ->assertOk()
        ->assertInertia(fn (Assert $page) => $page
            ->where('canManage', true));
});

test('must select at least one valid granular permission', function () {
    $deps = serverUsersTestDependencies();
    $newUser = User::factory()->create();

    actingAs($deps['user']);

    post("/server/{$deps['server']->id}/users", [
        'email' => $newUser->email,
        'permissions' => [],
    ])->assertSessionHasErrors('permissions');

    post("/server/{$deps['server']->id}/users", [
        'email' => $newUser->email,
        'permissions' => ['invalid.permission'],
    ])->assertSessionHasErrors('permissions.0');
});

test('subuser with user read permission cannot manage subusers', function () {
    $deps = serverUsersTestDependencies();
    $subuser = User::factory()->create();
    $target = User::factory()->create(['email' => 'target@example.com']);

    $su = ServerUser::factory()->create([
        'server_id' => $deps['server']->id,
        'user_id' => $subuser->id,
        'email' => $subuser->email,
        'permissions' => [ServerUser::PERMISSION_USER_READ, ServerUser::PERMISSION_SETTINGS_READ],
    ]);

    actingAs($subuser);

    post("/server/{$deps['server']->id}/users", [
        'email' => 'target@example.com',
        'permissions' => [ServerUser::PERMISSION_CONTROL_CONSOLE],
    ])->assertForbidden();

    post("/server/{$deps['server']->id}/users", [
        'email' => 'not-an-email',
        'permissions' => ['invalid.permission'],
    ])->assertForbidden();

    patch("/server/{$deps['server']->id}/users/{$su->id}", [
        'permissions' => [ServerUser::PERMISSION_CONTROL_CONSOLE],
    ])->assertForbidden();

    patch("/server/{$deps['server']->id}/users/{$su->id}", [
        'permissions' => ['invalid.permission'],
    ])->assertForbidden();

    delete("/server/{$deps['server']->id}/users/{$su->id}")->assertForbidden();

    expect(ServerUser::query()->where('user_id', $target->id)->exists())->toBeFalse();
});

test('subuser additions, updates, and removals are logged for admins', function () {
    $deps = serverUsersTestDependencies();
    $existing = User::factory()->create(['email' => 'logged@example.com']);

    actingAs($deps['user']);

    post("/server/{$deps['server']->id}/users", [
        'email' => 'logged@example.com',
        'permissions' => [ServerUser::PERMISSION_CONTROL_CONSOLE],
    ])->assertRedirect();

    post("/server/{$deps['server']->id}/users", [
        'email' => 'logged@example.com',
        'permissions' => [ServerUser::PERMISSION_CONTROL_CONSOLE],
    ])->assertSessionHasErrors('email');

    $su = ServerUser::query()->where('user_id', $existing->id)->firstOrFail();

    patch("/server/{$deps['server']->id}/users/{$su->id}", [
        'permissions' => [ServerUser::PERMISSION_CONTROL_CONSOLE, ServerUser::PERMISSION_FILE_READ],
    ])->assertRedirect();

    delete("/server/{$deps['server']->id}/users/{$su->id}")->assertRedirect();

    $logs = UserActivity::query()
        ->where('user_id', $deps['user']->id)
        ->orderBy('id')
        ->get();

    expect($logs)->toHaveCount(4);
    expect($logs[0]->action)->toBe('Added server subuser');
    expect($logs[0]->context['target_email'])->toBe('logged@example.com');
    expect($logs[0]->context['admin_audit']['account_matched'])->toBeTrue();
    expect($logs[1]->action)->toBe('Rejected server subuser request');
    expect($logs[1]->context['outcome'])->toBe('duplicate_rejected');
    expect($logs[2]->action)->toBe('Updated server subuser permissions');
    expect($logs[2]->context['previous_permissions'])->toBe([ServerUser::PERMISSION_CONTROL_CONSOLE]);
    expect($logs[2]->context['permissions'])->toBe([ServerUser::PERMISSION_CONTROL_CONSOLE, ServerUser::PERMISSION_FILE_READ]);
    expect($logs[3]->action)->toBe('Removed server subuser');
    expect($logs[3]->context['removed_permissions'])->toBe([ServerUser::PERMISSION_CONTROL_CONSOLE, ServerUser::PERMISSION_FILE_READ]);
});
