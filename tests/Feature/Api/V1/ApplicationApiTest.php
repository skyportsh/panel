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

    $this->withToken($token)->getJson('/api/v1/application/servers?include=user,node,cargo,allocation&pagination=cursor')->assertOk()->assertJsonPath('meta.pagination.mode', 'cursor');
    $this->withToken($token)->getJson("/api/v1/application/servers/{$serverId}/install-log")->assertOk();
    $this->withToken($token)->patchJson("/api/v1/application/servers/{$serverId}/startup", ['startup_command' => 'java -Xms1G -jar server.jar'])->assertOk();
    $this->withToken($token)->postJson("/api/v1/application/servers/{$serverId}/reinstall")->assertOk();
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
