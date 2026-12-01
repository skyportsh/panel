<?php

use App\Models\Allocation;
use App\Models\ApiKey;
use App\Models\Backup;
use App\Models\Cargo;
use App\Models\DatabaseHost;
use App\Models\FirewallRule;
use App\Models\Interconnect;
use App\Models\Location;
use App\Models\Node;
use App\Models\NodeCredential;
use App\Models\Server;
use App\Models\ServerDatabase;
use App\Models\ServerUser;
use App\Models\User;
use App\Models\Workflow;
use App\Services\Api\ApiKeyService;
use Illuminate\Support\Str;

function createServerFixture(?User $owner = null, array $serverOverrides = []): array
{
    $owner ??= User::factory()->create();
    $location = Location::factory()->create();
    $node = Node::factory()->create([
        'location_id' => $location->id,
        'daemon_uuid' => (string) Str::uuid(),
        'fqdn' => 'node-'.Str::lower(Str::random(6)).'.example.com',
        'daemon_port' => 2800,
        'use_ssl' => true,
        'status' => 'online',
        'last_seen_at' => now(),
    ]);

    NodeCredential::factory()->create([
        'node_id' => $node->id,
        'daemon_callback_token' => 'callback-token',
    ]);

    $cargo = Cargo::factory()->create();
    $allocation = Allocation::factory()->create(['node_id' => $node->id]);

    $server = Server::factory()->create([
        'user_id' => $owner->id,
        'node_id' => $node->id,
        'cargo_id' => $cargo->id,
        'allocation_id' => $allocation->id,
        'status' => 'running',
        ...$serverOverrides,
    ]);

    return compact('owner', 'location', 'node', 'cargo', 'allocation', 'server');
}

test('client api intersects subuser permissions with api key permissions and enforces fail-closed server scope', function () {
    $owner = User::factory()->create();
    $subuser = User::factory()->create();
    $fixture1 = createServerFixture($owner, ['name' => 'Alpha Server']);
    $fixture2 = createServerFixture($owner, ['name' => 'Beta Server']);

    // Subuser only has server-level backup.read and database.read (without view_password).
    ServerUser::query()->create([
        'server_id' => $fixture1['server']->id,
        'user_id' => $subuser->id,
        'email' => $subuser->email,
        'permissions' => [
            ServerUser::PERMISSION_BACKUP_READ,
            ServerUser::PERMISSION_DATABASE_READ,
        ],
    ]);

    // Give subuser a wildcard API key: user permissions must still cap what they can do.
    $subuserWildcard = app(ApiKeyService::class)->create($subuser, ApiKey::TYPE_CLIENT, [
        'name' => 'Subuser Wildcard',
        'permissions' => ['*'],
    ]);

    $this->withToken($subuserWildcard['plainTextToken'])
        ->getJson("/api/v1/client/servers/{$fixture1['server']->id}/backups")
        ->assertOk()
        ->assertJsonPath('object', 'list');

    // Cannot create backups because ServerUser lacks backup.create even though key has *.
    $this->withToken($subuserWildcard['plainTextToken'])
        ->postJson("/api/v1/client/servers/{$fixture1['server']->id}/backups", ['name' => 'Blocked'])
        ->assertForbidden();

    // Cannot access unshared server.
    $this->withToken($subuserWildcard['plainTextToken'])
        ->getJson("/api/v1/client/servers/{$fixture2['server']->id}")
        ->assertForbidden();

    // Owner key scoped explicitly to [] denies ALL servers (fail-closed).
    $emptyScopedOwnerKey = app(ApiKeyService::class)->create($owner, ApiKey::TYPE_CLIENT, [
        'name' => 'No Servers Allowed',
        'permissions' => ['server.read', 'backup.read'],
        'allowed_servers' => [],
    ]);

    $this->withToken($emptyScopedOwnerKey['plainTextToken'])
        ->getJson('/api/v1/client/servers')
        ->assertOk()
        ->assertJsonCount(0, 'data');

    $this->withToken($emptyScopedOwnerKey['plainTextToken'])
        ->getJson("/api/v1/client/servers/{$fixture1['server']->id}")
        ->assertForbidden()
        ->assertJsonPath('errors.0.code', 'AuthorizationException');

    // Owner key scoped to server 1 sees only server 1 and cannot access server 2.
    $singleServerKey = app(ApiKeyService::class)->create($owner, ApiKey::TYPE_CLIENT, [
        'name' => 'Single Server Only',
        'permissions' => ['server.read', 'backup.read'],
        'allowed_servers' => [$fixture1['server']->id],
    ]);

    $this->withToken($singleServerKey['plainTextToken'])
        ->getJson('/api/v1/client/servers')
        ->assertOk()
        ->assertJsonCount(1, 'data')
        ->assertJsonPath('data.0.attributes.id', $fixture1['server']->id);

    $this->withToken($singleServerKey['plainTextToken'])
        ->getJson("/api/v1/client/servers/{$fixture2['server']->id}")
        ->assertForbidden();
});

test('database password is only returned when both api key and user hold database.view_password', function () {
    $owner = User::factory()->create();
    $fixture = createServerFixture($owner);
    $host = DatabaseHost::factory()->create(['node_id' => $fixture['node']->id]);

    ServerDatabase::factory()->create([
        'server_id' => $fixture['server']->id,
        'database_host_id' => $host->id,
        'database' => 's1_testdb',
        'username' => 'u1_test',
        'password' => 'TopSecretDbPass!1',
    ]);

    $keyWithoutPasswordPerm = app(ApiKeyService::class)->create($owner, ApiKey::TYPE_CLIENT, [
        'name' => 'ReadOnly DB Key',
        'permissions' => ['database.read'],
    ]);

    $this->withToken($keyWithoutPasswordPerm['plainTextToken'])
        ->getJson("/api/v1/client/servers/{$fixture['server']->id}/databases")
        ->assertOk()
        ->assertJsonPath('meta.can_view_password', false)
        ->assertJsonPath('data.0.attributes.password', null);

    $keyWithPasswordPerm = app(ApiKeyService::class)->create($owner, ApiKey::TYPE_CLIENT, [
        'name' => 'Full DB Key',
        'permissions' => ['database.read', 'database.view_password'],
    ]);

    $this->withToken($keyWithPasswordPerm['plainTextToken'])
        ->getJson("/api/v1/client/servers/{$fixture['server']->id}/databases")
        ->assertOk()
        ->assertJsonPath('meta.can_view_password', true)
        ->assertJsonPath('data.0.attributes.password', 'TopSecretDbPass!1');
});

test('websocket jwt contains intersected granular key permissions and never the power alias', function () {
    $owner = User::factory()->create();
    $fixture = createServerFixture($owner);

    $partialKey = app(ApiKeyService::class)->create($owner, ApiKey::TYPE_CLIENT, [
        'name' => 'Console Read + Start Only',
        'permissions' => ['control.console', 'control.start'],
    ]);

    $partialResponse = $this->withToken($partialKey['plainTextToken'])
        ->getJson("/api/v1/client/servers/{$fixture['server']->id}/websocket")
        ->assertOk();

    $partialClaims = json_decode(
        (string) hex2bin(explode('.', (string) $partialResponse->json('attributes.token'))[0]),
        true,
    );

    expect($partialClaims['permissions'])->toContain('control.console', 'control.start')
        ->and($partialClaims['permissions'])->not->toContain('power', 'control.stop', 'file.read');

    $allPowerKey = app(ApiKeyService::class)->create($owner, ApiKey::TYPE_CLIENT, [
        'name' => 'Full Control',
        'permissions' => ['control.console', 'control.start', 'control.stop', 'control.restart', 'control.kill'],
    ]);

    $fullResponse = $this->withToken($allPowerKey['plainTextToken'])
        ->getJson("/api/v1/client/servers/{$fixture['server']->id}/websocket")
        ->assertOk();

    $fullClaims = json_decode(
        (string) hex2bin(explode('.', (string) $fullResponse->json('attributes.token'))[0]),
        true,
    );

    expect($fullClaims['permissions'])
        ->toContain('control.start', 'control.stop', 'control.restart', 'control.kill')
        ->not->toContain('power')
        ->not->toContain('control.reinstall');

    $reinstallKey = app(ApiKeyService::class)->create($owner, ApiKey::TYPE_CLIENT, [
        'name' => 'Owner Reinstall',
        'permissions' => ['control.console', 'control.reinstall'],
    ]);

    $reinstallResponse = $this->withToken($reinstallKey['plainTextToken'])
        ->getJson("/api/v1/client/servers/{$fixture['server']->id}/websocket")
        ->assertOk();

    $reinstallClaims = json_decode(
        (string) hex2bin(explode('.', (string) $reinstallResponse->json('attributes.token'))[0]),
        true,
    );

    expect($reinstallClaims['permissions'])->toContain('control.reinstall')
        ->not->toContain('power');
});

test('websocket jwt never grants reinstall to a subuser even with a full control api key', function () {
    $owner = User::factory()->create();
    $subuser = User::factory()->create();
    $fixture = createServerFixture($owner);

    ServerUser::factory()->create([
        'server_id' => $fixture['server']->id,
        'user_id' => $subuser->id,
        'permissions' => ['control.console', 'control.start', 'control.stop', 'control.restart', 'control.kill'],
    ]);

    $key = app(ApiKeyService::class)->create($subuser, ApiKey::TYPE_CLIENT, [
        'name' => 'Subuser Full Control',
        'permissions' => ['control.console', 'control.start', 'control.stop', 'control.restart', 'control.kill', 'control.reinstall'],
    ]);

    $response = $this->withToken($key['plainTextToken'])
        ->getJson("/api/v1/client/servers/{$fixture['server']->id}/websocket")
        ->assertOk();

    $claims = json_decode((string) hex2bin(explode('.', (string) $response->json('attributes.token'))[0]), true);

    expect($claims['permissions'])->not->toContain('control.reinstall')
        ->not->toContain('power')
        ->not->toContain('*');
});

test('client api subuser endpoint preserves non-enumerating privacy by omitting user ids and names', function () {
    $owner = User::factory()->create();
    $subuser = User::factory()->create([
        'name' => 'Hidden Real Display Name',
        'email' => 'teammate@example.com',
    ]);
    $fixture = createServerFixture($owner);

    ServerUser::query()->create([
        'server_id' => $fixture['server']->id,
        'user_id' => $subuser->id,
        'email' => $subuser->email,
        'permissions' => [ServerUser::PERMISSION_USER_READ],
    ]);

    $ownerKey = app(ApiKeyService::class)->create($owner, ApiKey::TYPE_CLIENT, [
        'name' => 'Owner Subuser Admin',
        'permissions' => ['user.*'],
    ]);

    $response = $this->withToken($ownerKey['plainTextToken'])
        ->getJson("/api/v1/client/servers/{$fixture['server']->id}/users")
        ->assertOk();

    $attrs = $response->json('data.0.attributes');

    expect($attrs)->not->toHaveKey('user_id')
        ->and($attrs)->not->toHaveKey('user')
        ->and($attrs['email'] ?? null)->toBe('teammate@example.com');
});

test('client api enforces anti-privilege escalation when creating or updating keys via api', function () {
    $owner = User::factory()->create();
    $fixture1 = createServerFixture($owner);
    $fixture2 = createServerFixture($owner);

    $limitedKey = app(ApiKeyService::class)->create($owner, ApiKey::TYPE_CLIENT, [
        'name' => 'Delegator Key',
        'permissions' => ['account.api_keys.*', 'server.read', 'backup.read'],
        'allowed_servers' => [$fixture1['server']->id],
    ]);

    // Cannot grant backup.create which parent lacks.
    $this->withToken($limitedKey['plainTextToken'])
        ->postJson('/api/v1/client/account/api-keys', [
            'name' => 'Escalated Perm Key',
            'permissions' => ['backup.create'],
            'allowed_servers' => [$fixture1['server']->id],
        ])
        ->assertForbidden()
        ->assertJsonPath('errors.0.code', 'PrivilegeEscalationDenied');

    // Cannot widen server scope beyond parent allowed_servers.
    $this->withToken($limitedKey['plainTextToken'])
        ->postJson('/api/v1/client/account/api-keys', [
            'name' => 'Escalated Server Scope',
            'permissions' => ['server.read'],
            'allowed_servers' => [$fixture1['server']->id, $fixture2['server']->id],
        ])
        ->assertForbidden()
        ->assertJsonPath('errors.0.code', 'PrivilegeEscalationDenied');

    // Cannot remove server scope (null) when parent is scoped.
    $this->withToken($limitedKey['plainTextToken'])
        ->postJson('/api/v1/client/account/api-keys', [
            'name' => 'Unscoped Escalation',
            'permissions' => ['server.read'],
            'allowed_servers' => null,
        ])
        ->assertForbidden();

    // Valid subset succeeds and returns secret token once.
    $createdResponse = $this->withToken($limitedKey['plainTextToken'])
        ->postJson('/api/v1/client/account/api-keys', [
            'name' => 'Valid Sub Key',
            'permissions' => ['server.read', 'backup.read'],
            'allowed_servers' => [$fixture1['server']->id],
        ])
        ->assertCreated();

    expect($createdResponse->json('meta.secret_token'))->toStartWith('skp_c_')
        ->and($createdResponse->json('attributes.permissions'))->toBe(['server.read', 'backup.read']);

    // Cannot mutate, un-revoke, or delete an existing broader/unscoped sibling key.
    $broaderRevokedKey = app(ApiKeyService::class)->create($owner, ApiKey::TYPE_CLIENT, [
        'name' => 'Broader Dormant Key',
        'permissions' => ['*'],
    ]);
    $broaderRevokedKey['apiKey']->forceFill(['revoked_at' => now()])->save();

    $this->withToken($limitedKey['plainTextToken'])
        ->patchJson("/api/v1/client/account/api-keys/{$broaderRevokedKey['apiKey']->id}", [
            'revoked' => false,
        ])
        ->assertForbidden();

    $this->withToken($limitedKey['plainTextToken'])
        ->deleteJson("/api/v1/client/account/api-keys/{$broaderRevokedKey['apiKey']->id}")
        ->assertForbidden();
});

test('client api blocks cross-server interconnect attach and detach when api key is scoped', function () {
    $owner = User::factory()->create();
    $fixture1 = createServerFixture($owner);
    $allocation2 = Allocation::factory()->create(['node_id' => $fixture1['node']->id]);
    $server2 = Server::factory()->create([
        'user_id' => $owner->id,
        'node_id' => $fixture1['node']->id,
        'cargo_id' => $fixture1['cargo']->id,
        'allocation_id' => $allocation2->id,
    ]);

    $scopedKey = app(ApiKeyService::class)->create($owner, ApiKey::TYPE_CLIENT, [
        'name' => 'Single Server Interconnect Key',
        'permissions' => ['interconnect.*', 'settings.read'],
        'allowed_servers' => [$fixture1['server']->id],
    ]);

    $ic = $this->withToken($scopedKey['plainTextToken'])
        ->postJson("/api/v1/client/servers/{$fixture1['server']->id}/networking/interconnect", ['name' => 'mesh-one'])
        ->assertCreated();
    $icId = $ic->json('attributes.id');

    $this->withToken($scopedKey['plainTextToken'])
        ->postJson("/api/v1/client/servers/{$fixture1['server']->id}/networking/interconnect/{$icId}/add-server", [
            'server_id' => $server2->id,
        ])
        ->assertForbidden();

    $this->withToken($scopedKey['plainTextToken'])
        ->postJson("/api/v1/client/servers/{$fixture1['server']->id}/networking/interconnect/{$icId}/remove-server", [
            'server_id' => $server2->id,
        ])
        ->assertForbidden();
});

test('client api forbids non-owner subuser from triggering reinstall', function () {
    $owner = User::factory()->create();
    $subuser = User::factory()->create();
    $fixture = createServerFixture($owner);

    ServerUser::factory()->create([
        'server_id' => $fixture['server']->id,
        'user_id' => $subuser->id,
        'permissions' => [ServerUser::PERMISSION_CONTROL_START],
    ]);

    $subKey = app(ApiKeyService::class)->create($subuser, ApiKey::TYPE_CLIENT, [
        'name' => 'Full Subuser Key',
        'permissions' => ['*'],
    ]);

    $this->withToken($subKey['plainTextToken'])
        ->postJson("/api/v1/client/servers/{$fixture['server']->id}/power", [
            'signal' => 'reinstall',
        ])
        ->assertForbidden();
});

test('client api child keys inherit parent ip, expiry, rate limit and cascade revoke', function () {
    $owner = User::factory()->create();
    $parentExpiry = now()->addDays(5)->startOfSecond();

    $parent = app(ApiKeyService::class)->create($owner, ApiKey::TYPE_CLIENT, [
        'name' => 'Parent Scoped Key',
        'permissions' => ['account.api_keys.*', 'account.read'],
        'allowed_ips' => ['203.0.113.0/24'],
        'expires_at' => $parentExpiry,
        'rate_limit' => 20,
    ]);

    $serverIp = ['REMOTE_ADDR' => '203.0.113.10'];

    // Cannot drop IP restriction or escape parent CIDR.
    $this->withServerVariables($serverIp)
        ->withToken($parent['plainTextToken'])
        ->postJson('/api/v1/client/account/api-keys', [
            'name' => 'Child Null IP',
            'permissions' => ['account.read'],
            'allowed_ips' => null,
            'expires_at' => now()->addDay()->toIso8601String(),
            'rate_limit' => 10,
        ])
        ->assertForbidden();

    $this->withServerVariables($serverIp)
        ->withToken($parent['plainTextToken'])
        ->postJson('/api/v1/client/account/api-keys', [
            'name' => 'Child Outside CIDR',
            'permissions' => ['account.read'],
            'allowed_ips' => ['203.0.114.5'],
            'expires_at' => now()->addDay()->toIso8601String(),
            'rate_limit' => 10,
        ])
        ->assertForbidden();

    // Cannot extend expiration beyond parent.
    $this->withServerVariables($serverIp)
        ->withToken($parent['plainTextToken'])
        ->postJson('/api/v1/client/account/api-keys', [
            'name' => 'Child Long Expiry',
            'permissions' => ['account.read'],
            'allowed_ips' => ['203.0.113.128/25'],
            'expires_at' => now()->addDays(10)->toIso8601String(),
            'rate_limit' => 10,
        ])
        ->assertForbidden();

    // Cannot exceed parent rate limit.
    $this->withServerVariables($serverIp)
        ->withToken($parent['plainTextToken'])
        ->postJson('/api/v1/client/account/api-keys', [
            'name' => 'Child High Rate Limit',
            'permissions' => ['account.read'],
            'allowed_ips' => ['203.0.113.128/25'],
            'expires_at' => now()->addDay()->toIso8601String(),
            'rate_limit' => 50,
        ])
        ->assertForbidden();

    // Valid contained child key stores parent_id and works inside envelope.
    $childRes = $this->withServerVariables($serverIp)
        ->withToken($parent['plainTextToken'])
        ->postJson('/api/v1/client/account/api-keys', [
            'name' => 'Valid Contained Child',
            'permissions' => ['account.read'],
            'allowed_ips' => ['203.0.113.128/25'],
            'expires_at' => now()->addDay()->toIso8601String(),
            'rate_limit' => 10,
        ])
        ->assertCreated();

    $childId = $childRes->json('attributes.id');
    $childToken = $childRes->json('meta.secret_token');

    expect(ApiKey::query()->find($childId)?->parent_id)->toBe($parent['apiKey']->id);

    $this->withServerVariables(['REMOTE_ADDR' => '203.0.113.130'])
        ->withToken($childToken)
        ->getJson('/api/v1/client/account')
        ->assertOk();

    // Revoking parent cascades immediately to child key.
    app(ApiKeyService::class)->update($parent['apiKey'], ['revoked' => true]);

    $this->withServerVariables(['REMOTE_ADDR' => '203.0.113.130'])
        ->withToken($childToken)
        ->getJson('/api/v1/client/account')
        ->assertUnauthorized();
});

test('client api returns uniform 404 on cross-tenant child server resources', function () {
    $ownerA = User::factory()->create();
    $ownerB = User::factory()->create();

    $fixtureA = createServerFixture($ownerA);
    $fixtureB = createServerFixture($ownerB);

    $otherBackup = Backup::factory()->create(['server_id' => $fixtureB['server']->id]);
    $hostB = DatabaseHost::factory()->create(['node_id' => $fixtureB['node']->id]);
    $otherDb = ServerDatabase::factory()->create(['server_id' => $fixtureB['server']->id, 'database_host_id' => $hostB->id]);
    $otherAlloc = Allocation::factory()->create(['node_id' => $fixtureB['node']->id, 'server_id' => $fixtureB['server']->id]);
    $otherRule = FirewallRule::factory()->create(['server_id' => $fixtureB['server']->id]);
    $otherSubuser = ServerUser::factory()->create(['server_id' => $fixtureB['server']->id]);
    $otherWorkflow = Workflow::factory()->create(['server_id' => $fixtureB['server']->id]);
    $otherIc = Interconnect::query()->create([
        'user_id' => $ownerB->id,
        'node_id' => $fixtureB['node']->id,
        'name' => 'other-tenant-mesh',
    ]);

    $keyA = app(ApiKeyService::class)->create($ownerA, ApiKey::TYPE_CLIENT, [
        'name' => 'Tenant A Key',
        'permissions' => ['*'],
    ]);

    $sid = $fixtureA['server']->id;
    $token = $keyA['plainTextToken'];

    $this->withToken($token)->getJson("/api/v1/client/servers/{$sid}/backups/{$otherBackup->id}")->assertNotFound();
    $this->withToken($token)->postJson("/api/v1/client/servers/{$sid}/backups/{$otherBackup->id}/restore")->assertNotFound();
    $this->withToken($token)->deleteJson("/api/v1/client/servers/{$sid}/backups/{$otherBackup->id}")->assertNotFound();
    $this->withToken($token)->postJson("/api/v1/client/servers/{$sid}/databases/{$otherDb->id}/rotate-password")->assertNotFound();
    $this->withToken($token)->deleteJson("/api/v1/client/servers/{$sid}/databases/{$otherDb->id}")->assertNotFound();
    $this->withToken($token)->patchJson("/api/v1/client/servers/{$sid}/networking/allocations/primary", ['allocation_id' => $otherAlloc->id])->assertNotFound();
    $this->withToken($token)->deleteJson("/api/v1/client/servers/{$sid}/networking/allocations/{$otherAlloc->id}")->assertNotFound();
    $this->withToken($token)->deleteJson("/api/v1/client/servers/{$sid}/networking/firewall/{$otherRule->id}")->assertNotFound();
    $this->withToken($token)->patchJson("/api/v1/client/servers/{$sid}/users/{$otherSubuser->id}", ['permissions' => ['control.console']])->assertNotFound();
    $this->withToken($token)->deleteJson("/api/v1/client/servers/{$sid}/users/{$otherSubuser->id}")->assertNotFound();
    $this->withToken($token)->getJson("/api/v1/client/servers/{$sid}/workflows/{$otherWorkflow->id}")->assertNotFound();
    $this->withToken($token)->patchJson("/api/v1/client/servers/{$sid}/workflows/{$otherWorkflow->id}", ['name' => 'pwn'])->assertNotFound();
    $this->withToken($token)->deleteJson("/api/v1/client/servers/{$sid}/workflows/{$otherWorkflow->id}")->assertNotFound();
    $this->withToken($token)->postJson("/api/v1/client/servers/{$sid}/networking/interconnect/{$otherIc->id}/join")->assertNotFound();
});

test('client api dynamically enforces narrowed parent ip, permissions, servers, rate limit and expiry on child keys', function () {
    $owner = User::factory()->create();
    $fixture1 = createServerFixture($owner);
    $fixture2 = createServerFixture($owner);

    $service = app(ApiKeyService::class);
    $parent = $service->create($owner, ApiKey::TYPE_CLIENT, [
        'name' => 'Dynamic Parent Key',
        'permissions' => ['account.*', 'server.read', 'backup.read', 'backup.create'],
        'allowed_ips' => ['203.0.113.0/24'],
        'allowed_servers' => [$fixture1['server']->id, $fixture2['server']->id],
        'rate_limit' => 25,
        'expires_at' => now()->addDays(5),
    ]);

    $childRes = $this->withServerVariables(['REMOTE_ADDR' => '203.0.113.5'])
        ->withToken($parent['plainTextToken'])
        ->postJson('/api/v1/client/account/api-keys', [
            'name' => 'Dynamic Child Key',
            'permissions' => ['account.*', 'server.read', 'backup.read'],
            'allowed_ips' => ['203.0.113.0/24'],
            'allowed_servers' => [$fixture1['server']->id, $fixture2['server']->id],
            'rate_limit' => 25,
            'expires_at' => now()->addDays(4)->toIso8601String(),
        ])
        ->assertCreated();

    $childId = $childRes->json('attributes.id');
    $childToken = $childRes->json('meta.secret_token');

    // Warm auth cache for child key.
    $this->withServerVariables(['REMOTE_ADDR' => '203.0.113.5'])
        ->withToken($childToken)
        ->getJson("/api/v1/client/servers/{$fixture2['server']->id}/backups")
        ->assertOk();

    // Narrow parent dynamically via service + direct model updates:
    // 1. Narrow parent IP allowlist away from child's source IP.
    $service->update($parent['apiKey'], ['allowed_ips' => ['198.51.100.0/24']]);
    $this->withServerVariables(['REMOTE_ADDR' => '203.0.113.5'])
        ->withToken($childToken)
        ->getJson('/api/v1/client/account')
        ->assertForbidden();

    // Move parent IP to /25 including 203.0.113.130, so 203.0.113.5 still fails while 203.0.113.130 passes,
    // and verify child cannot delegate 203.0.113.0/24 to grandchild either.
    $parent['apiKey']->update(['allowed_ips' => ['203.0.113.128/25']]);
    $this->withServerVariables(['REMOTE_ADDR' => '203.0.113.5'])
        ->withToken($childToken)
        ->getJson('/api/v1/client/account')
        ->assertForbidden();

    $this->withServerVariables(['REMOTE_ADDR' => '203.0.113.130'])
        ->withToken($childToken)
        ->postJson('/api/v1/client/account/api-keys', [
            'name' => 'Escalated Grandchild',
            'permissions' => ['account.read'],
            'allowed_ips' => ['203.0.113.0/24'],
            'allowed_servers' => [$fixture1['server']->id],
            'rate_limit' => 10,
            'expires_at' => now()->addDay()->toIso8601String(),
        ])
        ->assertForbidden();

    // 2. Narrow parent permissions (remove backup.read) and allowed_servers (remove server 2).
    $this->travel(65)->seconds();

    $service->update($parent['apiKey'], [
        'permissions' => ['account.read', 'server.read'],
        'allowed_servers' => [$fixture1['server']->id],
        'rate_limit' => 2,
    ]);

    $this->withServerVariables(['REMOTE_ADDR' => '203.0.113.130'])
        ->withToken($childToken)
        ->getJson("/api/v1/client/servers/{$fixture2['server']->id}")
        ->assertForbidden()
        ->assertHeader('X-RateLimit-Limit', '2');

    $this->withServerVariables(['REMOTE_ADDR' => '203.0.113.130'])
        ->withToken($childToken)
        ->getJson("/api/v1/client/servers/{$fixture1['server']->id}/backups")
        ->assertForbidden()
        ->assertHeader('X-RateLimit-Limit', '2');

    // 3. Lowered parent rate_limit (2/min) caps child immediately -> 3rd request hits 429.
    $this->withServerVariables(['REMOTE_ADDR' => '203.0.113.130'])
        ->withToken($childToken)
        ->getJson("/api/v1/client/servers/{$fixture1['server']->id}")
        ->assertTooManyRequests();

    // 4. Shorten parent expires_at into the past -> child expires immediately.
    $this->travel(65)->seconds();
    $parent['apiKey']->update(['expires_at' => now()->subMinute()]);
    $this->withServerVariables(['REMOTE_ADDR' => '203.0.113.130'])
        ->withToken($childToken)
        ->getJson('/api/v1/client/account')
        ->assertUnauthorized();

    // 5. Direct Eloquent deletion of an active parent also evicts descendant caches pre-FK cascade.
    $freshParent = $service->create($owner, ApiKey::TYPE_CLIENT, [
        'name' => 'Eloquent Delete Parent',
        'permissions' => ['account.*'],
    ]);
    $freshChildRes = $this->withToken($freshParent['plainTextToken'])
        ->postJson('/api/v1/client/account/api-keys', [
            'name' => 'Eloquent Delete Child',
            'permissions' => ['account.read'],
        ])
        ->assertCreated();
    $freshChildToken = $freshChildRes->json('meta.secret_token');

    // Warm child cache first.
    $this->withToken($freshChildToken)
        ->getJson('/api/v1/client/account')
        ->assertOk();

    // Delete parent directly via Eloquent without calling ApiKeyService::delete().
    $freshParent['apiKey']->delete();

    $this->withToken($freshChildToken)
        ->getJson('/api/v1/client/account')
        ->assertUnauthorized();
});

test('client api returns 403 not 422 when probing unowned or unscoped server settings/startup with invalid docker_image', function () {
    $ownerA = User::factory()->create();
    $ownerB = User::factory()->create();

    $fixtureA = createServerFixture($ownerA);
    $fixtureB = createServerFixture($ownerB);

    // Owner A with wildcard key probing Owner B's unowned server with an invalid docker_image must get 403, not 422.
    $keyA = app(ApiKeyService::class)->create($ownerA, ApiKey::TYPE_CLIENT, [
        'name' => 'Tenant A Wildcard Key',
        'permissions' => ['*'],
    ]);

    $this->withToken($keyA['plainTextToken'])
        ->patchJson("/api/v1/client/servers/{$fixtureB['server']->id}/settings/startup", [
            'docker_image' => 'ghcr.io/attacker/invalid:probe',
        ])
        ->assertForbidden()
        ->assertJsonPath('errors.0.code', 'AuthorizationException');

    // Owner A's own server but API key scoped away from that server must also get 403, not 422.
    $otherOwned = createServerFixture($ownerA);
    $scopedKeyA = app(ApiKeyService::class)->create($ownerA, ApiKey::TYPE_CLIENT, [
        'name' => 'Scoped Key A',
        'permissions' => ['settings.startup'],
        'allowed_servers' => [$otherOwned['server']->id],
    ]);

    $this->withToken($scopedKeyA['plainTextToken'])
        ->patchJson("/api/v1/client/servers/{$fixtureA['server']->id}/settings/startup", [
            'docker_image' => 'ghcr.io/attacker/invalid:probe',
        ])
        ->assertForbidden()
        ->assertJsonPath('errors.0.code', 'AuthorizationException');

    // Subuser lacking settings.startup probing with an invalid docker_image must get 403, not 422.
    $subuser = User::factory()->create();
    ServerUser::factory()->create([
        'server_id' => $fixtureA['server']->id,
        'user_id' => $subuser->id,
        'permissions' => [ServerUser::PERMISSION_SETTINGS_READ],
    ]);
    $subuserKey = app(ApiKeyService::class)->create($subuser, ApiKey::TYPE_CLIENT, [
        'name' => 'Subuser Wildcard',
        'permissions' => ['*'],
    ]);

    $this->withToken($subuserKey['plainTextToken'])
        ->patchJson("/api/v1/client/servers/{$fixtureA['server']->id}/settings/startup", [
            'docker_image' => 'ghcr.io/attacker/invalid:probe',
        ])
        ->assertForbidden()
        ->assertJsonPath('errors.0.code', 'AuthorizationException');
});

test('client api authorizes form requests before validation on firewall, power, and api key updates', function () {
    $ownerA = User::factory()->create();
    $ownerB = User::factory()->create();

    $fixtureA = createServerFixture($ownerA);
    $fixtureB = createServerFixture($ownerB);

    $keyA = app(ApiKeyService::class)->create($ownerA, ApiKey::TYPE_CLIENT, [
        'name' => 'Tenant A Key',
        'permissions' => ['*'],
    ]);

    // Invalid firewall payload against unowned server -> 403, not 422.
    $this->withToken($keyA['plainTextToken'])
        ->postJson("/api/v1/client/servers/{$fixtureB['server']->id}/networking/firewall", [
            'direction' => 'invalid-direction',
        ])
        ->assertForbidden();

    // Invalid power signal against unowned server -> 403, not 422.
    $this->withToken($keyA['plainTextToken'])
        ->postJson("/api/v1/client/servers/{$fixtureB['server']->id}/power", [
            'signal' => 'not-a-signal',
        ])
        ->assertForbidden();

    // Probing a foreign user's API key with invalid fields preserves 404, not 422.
    $foreignKeyB = app(ApiKeyService::class)->create($ownerB, ApiKey::TYPE_CLIENT, [
        'name' => 'Tenant B Key',
        'permissions' => ['server.read'],
    ]);

    $this->withToken($keyA['plainTextToken'])
        ->patchJson("/api/v1/client/account/api-keys/{$foreignKeyB['apiKey']->id}", [
            'permissions' => ['invalid.permission'],
            'allowed_servers' => [999999],
        ])
        ->assertNotFound();

    // Restricted client key probing an owned broader key with invalid fields gets 403, not 422.
    $restrictedKeyA = app(ApiKeyService::class)->create($ownerA, ApiKey::TYPE_CLIENT, [
        'name' => 'Restricted Key A',
        'permissions' => ['account.api_keys.*', 'server.read'],
    ]);

    $this->withToken($restrictedKeyA['plainTextToken'])
        ->patchJson("/api/v1/client/account/api-keys/{$keyA['apiKey']->id}", [
            'permissions' => ['invalid.permission'],
        ])
        ->assertForbidden();
});
