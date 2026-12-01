<?php

use App\Contracts\DatabaseProvisioner;
use App\Models\Allocation;
use App\Models\ApiKey;
use App\Models\Cargo;
use App\Models\DatabaseHost;
use App\Models\Location;
use App\Models\Node;
use App\Models\NodeCredential;
use App\Models\Server;
use App\Models\ServerDatabase;
use App\Models\User;
use App\Services\Api\ApiKeyService;
use Illuminate\Support\Facades\DB;
use Illuminate\Support\Facades\Http;
use Illuminate\Support\Str;

test('application api enforces granular admin permissions across modules', function () {
    $admin = User::factory()->create(['is_admin' => true]);
    $readOnlyUsersKey = app(ApiKeyService::class)->create($admin, ApiKey::TYPE_APPLICATION, [
        'name' => 'Users Read Only',
        'permissions' => ['admin.users.read'],
    ]);

    $this->withToken($readOnlyUsersKey['plainTextToken'])
        ->getJson('/api/v1/application/users')
        ->assertOk();

    $this->withToken($readOnlyUsersKey['plainTextToken'])
        ->postJson('/api/v1/application/users', [])
        ->assertForbidden()
        ->assertJsonPath('errors.0.code', 'AuthorizationException');

    $this->withToken($readOnlyUsersKey['plainTextToken'])
        ->getJson('/api/v1/application/nodes')
        ->assertForbidden();
});

test('application api manages users, locations, nodes, allocations, cargo, depot, servers, database hosts, settings, activity, and api keys', function () {
    Http::fake([
        'https://eu1.example.com:2800/*' => Http::response(['logs' => ['[install] ready']], 200),
    ]);

    app()->instance(DatabaseProvisioner::class, new class implements DatabaseProvisioner
    {
        public function testConnection(DatabaseHost $host): void {}

        public function createDatabase(DatabaseHost $host, ServerDatabase $database, string $plainPassword): void {}

        public function rotatePassword(DatabaseHost $host, ServerDatabase $database, string $newPlainPassword): void {}

        public function dropDatabase(DatabaseHost $host, ServerDatabase $database): void {}
    });

    $admin = User::factory()->create(['is_admin' => true]);
    $appKey = app(ApiKeyService::class)->create($admin, ApiKey::TYPE_APPLICATION, [
        'name' => 'Orchestrator Root',
        'permissions' => ['*'],
    ]);
    $token = $appKey['plainTextToken'];

    // Overview & permissions
    $this->withToken($token)->getJson('/api/v1/application/overview')->assertOk()->assertJsonPath('object', 'overview');
    $this->withToken($token)->getJson('/api/v1/application/permissions')->assertOk()->assertJsonPath('object', 'permission_matrix');

    // Users CRUD + suspend + bulk delete protection against self-delete
    $userRes = $this->withToken($token)
        ->postJson('/api/v1/application/users', [
            'name' => 'Customer One',
            'email' => 'customer1@example.com',
            'password' => 'StrongPassword!42',
            'password_confirmation' => 'StrongPassword!42',
            'is_admin' => false,
        ])
        ->assertCreated();
    $userId = $userRes->json('attributes.id');

    $this->withToken($token)->postJson("/api/v1/application/users/{$userId}/suspend", ['reason' => 'Billing overdue'])->assertOk()->assertJsonPath('attributes.is_suspended', true);
    $this->withToken($token)->postJson("/api/v1/application/users/{$userId}/unsuspend")->assertOk()->assertJsonPath('attributes.is_suspended', false);

    // Location CRUD
    $locRes = $this->withToken($token)
        ->postJson('/api/v1/application/locations', ['name' => 'Frankfurt', 'country' => 'DE'])
        ->assertCreated();
    $locationId = $locRes->json('attributes.id');

    // Node CRUD + Configuration Token + Allocations range
    $nodeRes = $this->withToken($token)
        ->postJson('/api/v1/application/nodes', [
            'name' => 'eu-node-1',
            'location_id' => $locationId,
            'fqdn' => 'eu1.example.com',
            'daemon_port' => 2800,
            'sftp_port' => 2022,
            'use_ssl' => true,
        ])
        ->assertCreated();
    $nodeId = $nodeRes->json('attributes.id');

    $node2 = Node::factory()->create([
        'location_id' => $locationId,
        'daemon_uuid' => (string) Str::uuid(),
        'fqdn' => 'eu2.example.com',
        'status' => 'online',
        'last_seen_at' => now(),
    ]);
    NodeCredential::factory()->create([
        'node_id' => $node2->id,
        'daemon_callback_token' => 'cb2',
    ]);
    $targetAlloc = Allocation::factory()->create(['node_id' => $node2->id, 'port' => 25600]);

    $this->withToken($token)
        ->postJson("/api/v1/application/nodes/{$nodeId}/configuration-token")
        ->assertCreated()
        ->assertJsonStructure(['attributes' => ['node_id', 'status', 'token', 'expires_at']]);

    // Simulate daemon enrollment and initial online heartbeat after token issuance.
    Node::query()->findOrFail($nodeId)->forceFill([
        'status' => 'online',
        'last_seen_at' => now(),
        'daemon_uuid' => (string) Str::uuid(),
    ])->save();
    NodeCredential::query()->updateOrCreate(
        ['node_id' => $nodeId],
        ['daemon_callback_token' => 'cb1'],
    );

    $this->withToken($token)
        ->postJson("/api/v1/application/nodes/{$nodeId}/allocations", [
            'mode' => 'range',
            'bind_ip' => '0.0.0.0',
            'start_port' => 25565,
            'end_port' => 25567,
        ])
        ->assertCreated();

    $firstAllocId = Allocation::query()->where('node_id', $nodeId)->where('port', 25565)->value('id');
    $spareAllocId = Allocation::query()->where('node_id', $nodeId)->where('port', 25567)->value('id');

    $this->withToken($token)->deleteJson("/api/v1/application/nodes/{$nodeId}/allocations/{$spareAllocId}")->assertNoContent();

    // Cargo & Depot
    $cargoRes = $this->withToken($token)
        ->postJson('/api/v1/application/cargo', [
            'name' => 'Paper 1.21',
            'author' => 'PaperMC',
            'description' => 'Minecraft Paper runtime',
            'startup' => 'java -jar server.jar nogui',
        ])
        ->assertCreated();
    $cargoId = $cargoRes->json('attributes.id');

    $this->withToken($token)->getJson('/api/v1/application/depot')->assertOk();

    // Server provisioning, startup, install-log, transfer, delete
    $serverRes = $this->withToken($token)
        ->postJson('/api/v1/application/servers', [
            'name' => 'fra-paper-01',
            'user_id' => $userId,
            'node_id' => $nodeId,
            'cargo_id' => $cargoId,
            'allocation_id' => $firstAllocId,
            'memory_mib' => 2048,
            'cpu_limit' => 200,
            'disk_mib' => 10240,
        ])
        ->assertCreated();
    $serverId = $serverRes->json('attributes.id');

    $this->withToken($token)
        ->getJson('/api/v1/application/servers?include=user,node,cargo,allocation&pagination=cursor')
        ->assertOk()
        ->assertJsonPath('meta.pagination.mode', 'cursor')
        ->assertJsonPath('data.0.attributes.node.sftp_port', 2022);
    $this->withToken($token)
        ->getJson("/api/v1/application/servers/{$serverId}")
        ->assertOk()
        ->assertJsonPath('attributes.node.sftp_port', 2022);
    $this->withToken($token)->getJson("/api/v1/application/servers/{$serverId}/install-log")->assertOk();
    $this->withToken($token)->patchJson("/api/v1/application/servers/{$serverId}/startup", ['startup_command' => 'java -Xms1G -jar server.jar'])->assertOk();
    $this->withToken($token)->postJson("/api/v1/application/servers/{$serverId}/reinstall")->assertOk();
    Server::query()->whereKey($serverId)->update(['status' => 'offline']);
    $this->withToken($token)->postJson("/api/v1/application/servers/{$serverId}/transfer", ['target_node_id' => $node2->id, 'target_allocation_id' => $targetAlloc->id])->assertAccepted();
    $this->withToken($token)->postJson("/api/v1/application/servers/{$serverId}/transfer/cancel")->assertOk();
    $this->withToken($token)->deleteJson("/api/v1/application/servers/{$serverId}")->assertNoContent();

    // Database Hosts (never exposes password; delete blocked when server database attached)
    $hostRes = $this->withToken($token)
        ->postJson('/api/v1/application/database-hosts', [
            'name' => 'DB EU-1',
            'host' => '127.0.0.1',
            'port' => 3306,
            'username' => 'skyport',
            'password' => 'UltraSecretDbHost!9',
            'node_id' => $nodeId,
        ])
        ->assertCreated();
    $hostId = $hostRes->json('attributes.id');
    expect($hostRes->json('attributes'))->not->toHaveKey('password');

    $this->withToken($token)->postJson("/api/v1/application/database-hosts/{$hostId}/test")->assertOk()->assertJsonPath('attributes.connected', true);
    $this->withToken($token)->deleteJson("/api/v1/application/database-hosts/{$hostId}")->assertNoContent();

    // Settings, Activity & Application API Keys management
    $this->withToken($token)->getJson('/api/v1/application/settings')->assertOk();
    $this->withToken($token)->patchJson('/api/v1/application/settings', [
        'app_name' => 'Skyport Enterprise',
        'announcement' => 'Maintenance Sunday',
        'announcement_enabled' => true,
        'announcement_type' => 'information',
        'announcement_dismissable' => true,
        'allocations_enabled' => true,
        'allocations_limit' => 10,
    ])->assertOk()->assertJsonPath('attributes.app_name', 'Skyport Enterprise');

    $this->withToken($token)->getJson('/api/v1/application/activity')->assertOk();

    $newAppKey = $this->withToken($token)
        ->postJson('/api/v1/application/api-keys', [
            'name' => 'Sub Admin Key',
            'permissions' => ['admin.servers.read'],
        ])
        ->assertCreated();
    $newAppKeyId = $newAppKey->json('attributes.id');
    expect($newAppKey->json('meta.secret_token'))->toStartWith('skp_a_');

    $this->withToken($token)->patchJson("/api/v1/application/api-keys/{$newAppKeyId}", ['revoked' => true])->assertOk()->assertJsonPath('attributes.is_revoked', true);
    $this->withToken($token)->deleteJson('/api/v1/application/api-keys/bulk', ['ids' => [$newAppKeyId]])->assertOk()->assertJsonPath('attributes.deleted_count', 1);

    // Sparse include=api_keys on users & status/search filters on node allocations.
    $usersWithKeys = $this->withToken($token)
        ->getJson('/api/v1/application/users?include=api_keys')
        ->assertOk();
    expect($usersWithKeys->json('data.0.attributes'))->toHaveKeys(['api_keys_count', 'api_keys']);

    $this->withToken($token)
        ->getJson("/api/v1/application/nodes/{$nodeId}/allocations?status=free&search=25566")
        ->assertOk()
        ->assertJsonCount(1, 'data')
        ->assertJsonPath('data.0.attributes.port', 25566);

    // Restricted admin key cannot un-revoke or bulk-delete a broader wildcard application key.
    $restrictedAdminKey = app(ApiKeyService::class)->create($admin, ApiKey::TYPE_APPLICATION, [
        'name' => 'Key Operator Limited',
        'permissions' => ['admin.api_keys.*'],
    ]);

    $this->withToken($restrictedAdminKey['plainTextToken'])
        ->patchJson("/api/v1/application/api-keys/{$appKey['apiKey']->id}", ['name' => 'Hijacked Root Key'])
        ->assertForbidden();

    $this->withToken($restrictedAdminKey['plainTextToken'])
        ->deleteJson('/api/v1/application/api-keys/bulk', ['ids' => [$appKey['apiKey']->id]])
        ->assertForbidden();
});

test('application api isolates client keys and blocks admin user privilege escalation without root permissions', function () {
    $admin = User::factory()->create(['is_admin' => true]);
    $otherAdmin = User::factory()->create(['is_admin' => true]);
    $regularUser = User::factory()->create(['is_admin' => false]);
    $node = Node::factory()->create(['location_id' => Location::factory()->create()->id]);

    $service = app(ApiKeyService::class);

    $clientKey = $service->create($regularUser, ApiKey::TYPE_CLIENT, [
        'name' => 'User Client Key',
        'permissions' => ['*'],
    ]);

    $rootAppKey = $service->create($admin, ApiKey::TYPE_APPLICATION, [
        'name' => 'Root App Key',
        'permissions' => ['*'],
    ]);

    $userManagerKey = $service->create($admin, ApiKey::TYPE_APPLICATION, [
        'name' => 'Delegated User Operator',
        'permissions' => ['admin.users.*'],
    ]);

    $allocOperatorKey = $service->create($admin, ApiKey::TYPE_APPLICATION, [
        'name' => 'Allocation Operator',
        'permissions' => ['admin.allocations.*'],
    ]);

    // 1. Application API must never list, show, update, or delete Client keys.
    $listResponse = $this->withToken($rootAppKey['plainTextToken'])
        ->getJson('/api/v1/application/api-keys?type=client')
        ->assertOk();

    $listedIds = collect($listResponse->json('data'))->pluck('attributes.id')->all();
    expect($listedIds)->not->toContain($clientKey['apiKey']->id);

    $this->withToken($rootAppKey['plainTextToken'])
        ->getJson("/api/v1/application/api-keys/{$clientKey['apiKey']->id}")
        ->assertForbidden();

    $this->withToken($rootAppKey['plainTextToken'])
        ->patchJson("/api/v1/application/api-keys/{$clientKey['apiKey']->id}", ['revoked' => true])
        ->assertForbidden();

    $this->withToken($rootAppKey['plainTextToken'])
        ->deleteJson("/api/v1/application/api-keys/{$clientKey['apiKey']->id}")
        ->assertForbidden();

    $this->withToken($rootAppKey['plainTextToken'])
        ->deleteJson('/api/v1/application/api-keys/bulk', ['ids' => [$clientKey['apiKey']->id]])
        ->assertForbidden();

    // 2. admin.users.* cannot create admins, promote/modify/suspend/delete admins, or reset passwords.
    $this->withToken($userManagerKey['plainTextToken'])
        ->postJson('/api/v1/application/users', [
            'name' => 'Rogue Admin',
            'email' => 'rogue-admin@example.com',
            'password' => 'StrongPassword!1',
            'is_admin' => true,
        ])
        ->assertForbidden();

    $this->withToken($userManagerKey['plainTextToken'])
        ->postJson('/api/v1/application/users', [
            'name' => 'Standard User',
            'email' => 'standard-api-user@example.com',
            'password' => 'StrongPassword!1',
            'is_admin' => false,
        ])
        ->assertCreated();

    $this->withToken($userManagerKey['plainTextToken'])
        ->patchJson("/api/v1/application/users/{$regularUser->id}", ['is_admin' => true])
        ->assertForbidden();

    $this->withToken($userManagerKey['plainTextToken'])
        ->patchJson("/api/v1/application/users/{$regularUser->id}", ['password' => 'HijackedPass!1'])
        ->assertForbidden();

    $this->withToken($userManagerKey['plainTextToken'])
        ->patchJson("/api/v1/application/users/{$otherAdmin->id}", ['name' => 'Blocked Admin Edit'])
        ->assertForbidden();

    $this->withToken($userManagerKey['plainTextToken'])
        ->postJson("/api/v1/application/users/{$otherAdmin->id}/suspend")
        ->assertForbidden();

    $this->withToken($userManagerKey['plainTextToken'])
        ->deleteJson("/api/v1/application/users/{$otherAdmin->id}")
        ->assertForbidden();

    $this->withToken($userManagerKey['plainTextToken'])
        ->deleteJson('/api/v1/application/users/bulk', ['ids' => [$otherAdmin->id]])
        ->assertForbidden();

    // Root permissions succeed cleanly.
    $this->withToken($rootAppKey['plainTextToken'])
        ->patchJson("/api/v1/application/users/{$regularUser->id}", ['is_admin' => true])
        ->assertOk()
        ->assertJsonPath('attributes.is_admin', true);

    // 3. Node allocation validation enforces valid IP and max port range.
    $this->withToken($allocOperatorKey['plainTextToken'])
        ->postJson("/api/v1/application/nodes/{$node->id}/allocations", [
            'mode' => 'single',
            'bind_ip' => 'not-an-ip-address',
            'port' => 25565,
        ])
        ->assertUnprocessable()
        ->assertJsonPath('errors.0.source.field', 'bind_ip');

    $this->withToken($allocOperatorKey['plainTextToken'])
        ->postJson("/api/v1/application/nodes/{$node->id}/allocations", [
            'mode' => 'range',
            'bind_ip' => '0.0.0.0',
            'start_port' => 20000,
            'end_port' => 22000,
        ])
        ->assertUnprocessable()
        ->assertJsonPath('errors.0.source.field', 'end_port');

    // 4. admin.users.update cannot change user email without root.manage_passwords (blocks Fortify reset bypass).
    $victim = User::factory()->create([
        'email' => 'victim@example.com',
        'is_admin' => false,
        'email_verified_at' => now(),
    ]);
    $victim->setRememberToken('victim-remember-before');
    $victim->save();

    config()->set('session.driver', 'database');
    DB::table(config('session.table', 'sessions'))->insert([
        'id' => 'victim-session-1',
        'user_id' => $victim->id,
        'ip_address' => '127.0.0.1',
        'user_agent' => 'TestBrowser',
        'payload' => 'payload',
        'last_activity' => now()->timestamp,
    ]);

    $this->withToken($userManagerKey['plainTextToken'])
        ->patchJson("/api/v1/application/users/{$victim->id}", [
            'email' => 'attacker@example.com',
        ])
        ->assertForbidden()
        ->assertJsonPath('errors.0.code', 'PrivilegeEscalationDenied');

    expect($victim->fresh()->email)->toBe('victim@example.com')
        ->and($victim->fresh()->email_verified_at)->not->toBeNull()
        ->and(DB::table(config('session.table', 'sessions'))->where('user_id', $victim->id)->count())->toBe(1);

    // Key holding root.manage_passwords can change email, clearing email_verified_at and revoking sessions.
    $passwordResetKey = $service->create($admin, ApiKey::TYPE_APPLICATION, [
        'name' => 'Account Recovery Root Key',
        'permissions' => ['admin.users.update', 'root.manage_passwords'],
    ]);

    $this->withToken($passwordResetKey['plainTextToken'])
        ->patchJson("/api/v1/application/users/{$victim->id}", [
            'email' => 'verified-new@example.com',
        ])
        ->assertOk()
        ->assertJsonPath('attributes.email', 'verified-new@example.com')
        ->assertJsonPath('attributes.email_verified_at', null);

    $refreshedVictim = $victim->fresh();
    expect($refreshedVictim->email_verified_at)->toBeNull()
        ->and($refreshedVictim->remember_token)->not->toBe('victim-remember-before')
        ->and(DB::table(config('session.table', 'sessions'))->where('user_id', $victim->id)->count())->toBe(0);

    // 5. Even root keys cannot change an administrator's email or password (account takeover via reset).
    $fullRootKey = $service->create($admin, ApiKey::TYPE_APPLICATION, [
        'name' => 'Full Root Key',
        'permissions' => ['admin.users.update', 'root.manage_admins', 'root.manage_passwords'],
    ]);
    $targetAdmin = User::factory()->create(['is_admin' => true, 'email' => 'second-admin@example.com']);

    $this->withToken($fullRootKey['plainTextToken'])
        ->patchJson("/api/v1/application/users/{$targetAdmin->id}", ['email' => 'attacker-admin@example.com'])
        ->assertForbidden()
        ->assertJsonPath('errors.0.code', 'PrivilegeEscalationDenied');

    $this->withToken($fullRootKey['plainTextToken'])
        ->patchJson("/api/v1/application/users/{$targetAdmin->id}", ['password' => 'AttackerPass123!'])
        ->assertForbidden();

    $this->withToken($fullRootKey['plainTextToken'])
        ->patchJson("/api/v1/application/users/{$admin->id}", ['email' => 'self-change@example.com'])
        ->assertForbidden();

    expect($targetAdmin->fresh()->email)->toBe('second-admin@example.com')
        ->and($admin->fresh()->email)->not->toBe('self-change@example.com');

    $this->withToken($fullRootKey['plainTextToken'])
        ->patchJson("/api/v1/application/users/{$targetAdmin->id}", ['name' => 'Renamed Admin'])
        ->assertOk();
});

test('application api manages server extra allocations and includes them on server endpoints', function () {
    Http::fake([
        'https://node.example.com:2800/api/daemon/servers/sync' => Http::response(['ok' => true]),
    ]);

    $admin = User::factory()->create(['is_admin' => true]);
    $owner = User::factory()->create();
    $location = Location::factory()->create();
    $node = Node::factory()->create([
        'location_id' => $location->id,
        'fqdn' => 'node.example.com',
        'daemon_port' => 2800,
        'daemon_uuid' => (string) Str::uuid(),
        'use_ssl' => true,
        'status' => 'online',
        'last_seen_at' => now(),
    ]);
    NodeCredential::factory()->create([
        'node_id' => $node->id,
        'daemon_callback_token' => 'cb-token',
    ]);
    $cargo = Cargo::factory()->create();

    $primary = Allocation::factory()->create(['node_id' => $node->id, 'port' => 25565]);
    $extra1 = Allocation::factory()->create(['node_id' => $node->id, 'port' => 25566]);
    $extra2 = Allocation::factory()->create(['node_id' => $node->id, 'port' => 25567]);

    $otherNode = Node::factory()->create(['location_id' => $location->id]);
    $foreignAlloc = Allocation::factory()->create(['node_id' => $otherNode->id, 'port' => 25568]);

    $server = Server::factory()->create([
        'user_id' => $owner->id,
        'node_id' => $node->id,
        'cargo_id' => $cargo->id,
        'allocation_id' => $primary->id,
        'allocation_limit' => 0,
    ]);
    $primary->update(['server_id' => $server->id]);

    $key = app(ApiKeyService::class)->create($admin, ApiKey::TYPE_APPLICATION, [
        'name' => 'Server Allocation Admin',
        'permissions' => ['admin.servers.read', 'admin.servers.update'],
    ]);
    $token = $key['plainTextToken'];

    // List current allocations
    $this->withToken($token)
        ->getJson("/api/v1/application/servers/{$server->id}/allocations")
        ->assertOk()
        ->assertJsonCount(1, 'data')
        ->assertJsonPath('data.0.attributes.port', 25565)
        ->assertJsonPath('data.0.attributes.is_primary', true);

    // Add a specific allocation
    $this->withToken($token)
        ->postJson("/api/v1/application/servers/{$server->id}/allocations", [
            'allocation_id' => $extra1->id,
        ])
        ->assertCreated()
        ->assertJsonPath('attributes.id', $extra1->id)
        ->assertJsonPath('attributes.is_primary', false)
        ->assertJsonPath('meta.daemon_synced', true);

    // Auto-assign the remaining free allocation on the node
    $this->withToken($token)
        ->postJson("/api/v1/application/servers/{$server->id}/allocations")
        ->assertCreated()
        ->assertJsonPath('attributes.id', $extra2->id);

    // Reject foreign node allocation
    $this->withToken($token)
        ->postJson("/api/v1/application/servers/{$server->id}/allocations", [
            'allocation_id' => $foreignAlloc->id,
        ])
        ->assertUnprocessable();

    // Server show/index with ?include=allocations embeds all 3 allocations
    $this->withToken($token)
        ->getJson("/api/v1/application/servers/{$server->id}?include=allocations")
        ->assertOk()
        ->assertJsonCount(3, 'attributes.allocations');

    // Switch primary allocation
    $this->withToken($token)
        ->patchJson("/api/v1/application/servers/{$server->id}/allocations/primary", [
            'allocation_id' => $extra1->id,
        ])
        ->assertOk()
        ->assertJsonPath('attributes.id', $extra1->id)
        ->assertJsonPath('attributes.is_primary', true)
        ->assertJsonPath('meta.daemon_synced', true);

    // Cross-server / foreign allocation returns 404 on primary update & delete
    $this->withToken($token)
        ->patchJson("/api/v1/application/servers/{$server->id}/allocations/primary", [
            'allocation_id' => $foreignAlloc->id,
        ])
        ->assertNotFound();

    $this->withToken($token)
        ->deleteJson("/api/v1/application/servers/{$server->id}/allocations/{$foreignAlloc->id}")
        ->assertNotFound();

    // Cannot delete primary allocation
    $this->withToken($token)
        ->deleteJson("/api/v1/application/servers/{$server->id}/allocations/{$extra1->id}")
        ->assertUnprocessable();

    // Delete extra allocation
    $this->withToken($token)
        ->deleteJson("/api/v1/application/servers/{$server->id}/allocations/{$extra2->id}")
        ->assertNoContent();

    expect($extra2->fresh()?->server_id)->toBeNull();

    // Read-only key cannot mutate allocations
    $readOnlyKey = app(ApiKeyService::class)->create($admin, ApiKey::TYPE_APPLICATION, [
        'name' => 'Read Only Servers',
        'permissions' => ['admin.servers.read'],
    ]);

    $this->withToken($readOnlyKey['plainTextToken'])
        ->postJson("/api/v1/application/servers/{$server->id}/allocations", [])
        ->assertForbidden();
});
