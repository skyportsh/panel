<?php

use App\Models\Allocation;
use App\Models\ApiKey;
use App\Models\Backup;
use App\Models\Cargo;
use App\Models\DatabaseHost;
use App\Models\Location;
use App\Models\Node;
use App\Models\NodeCredential;
use App\Models\Server;
use App\Models\ServerDatabase;
use App\Models\ServerUser;
use App\Models\User;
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

test('websocket jwt contains intersected key permissions and omits synthetic power alias unless all four signals are granted', function () {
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

    expect($fullClaims['permissions'])->toContain('power');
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
