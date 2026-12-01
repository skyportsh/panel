<?php

use App\Contracts\DatabaseProvisioner;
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
use App\Services\AppSettingsService;
use Illuminate\Http\UploadedFile;
use Illuminate\Support\Facades\Cache;
use Illuminate\Support\Facades\DB;
use Illuminate\Support\Facades\Hash;
use Illuminate\Support\Facades\Http;
use Illuminate\Support\Str;

function clientApiFixture(?User $owner = null, array $serverOverrides = []): array
{
    $owner ??= User::factory()->create();
    $location = Location::factory()->create();
    $node = Node::factory()->create([
        'location_id' => $location->id,
        'daemon_uuid' => (string) Str::uuid(),
        'fqdn' => 'node.example.com',
        'daemon_port' => 2800,
        'use_ssl' => true,
        'status' => 'online',
        'last_seen_at' => now(),
    ]);

    NodeCredential::factory()->create([
        'node_id' => $node->id,
        'daemon_callback_token' => 'callback-token',
    ]);

    $cargo = Cargo::factory()->create([
        'docker_images' => ['Java 21' => 'ghcr.io/skyport/java:21'],
    ]);
    $allocation = Allocation::factory()->create([
        'node_id' => $node->id,
        'bind_ip' => '0.0.0.0',
        'port' => 25565,
    ]);

    $server = Server::factory()->create([
        'user_id' => $owner->id,
        'node_id' => $node->id,
        'cargo_id' => $cargo->id,
        'allocation_id' => $allocation->id,
        'docker_image' => 'ghcr.io/skyport/java:21',
        'backup_limit' => 3,
        'database_limit' => 3,
        'allocation_limit' => 5,
        'status' => 'running',
        ...$serverOverrides,
    ]);

    $allocation->update(['server_id' => $server->id]);

    $key = app(ApiKeyService::class)->create($owner, ApiKey::TYPE_CLIENT, [
        'name' => 'Full Client Key',
        'permissions' => ['*'],
    ]);

    return [
        'owner' => $owner,
        'location' => $location,
        'node' => $node,
        'cargo' => $cargo,
        'allocation' => $allocation,
        'server' => $server,
        'token' => $key['plainTextToken'],
    ];
}

test('client account endpoints update profile with password check, rotate password, and manage personal keys', function () {
    $user = User::factory()->create(['email' => 'initial@example.com']);
    $key = app(ApiKeyService::class)->create($user, ApiKey::TYPE_CLIENT, [
        'name' => 'Account Manager Key',
        'permissions' => ['account.*'],
    ]);

    // Email change without current_password fails.
    $this->withToken($key['plainTextToken'])
        ->patchJson('/api/v1/client/account', [
            'name' => 'Updated User',
            'email' => 'changed@example.com',
        ])
        ->assertUnprocessable()
        ->assertJsonPath('errors.0.source.field', 'current_password');

    $this->withToken($key['plainTextToken'])
        ->patchJson('/api/v1/client/account', [
            'name' => 'Updated User',
            'email' => 'Changed@Example.com',
            'current_password' => 'password',
        ])
        ->assertOk()
        ->assertJsonPath('attributes.email', 'changed@example.com');

    // Auth cache for user is flushed immediately after email change.
    $this->withToken($key['plainTextToken'])
        ->getJson('/api/v1/client/account')
        ->assertOk()
        ->assertJsonPath('attributes.email', 'changed@example.com')
        ->assertJsonPath('attributes.email_verified_at', null);

    config()->set('session.driver', 'database');

    DB::table(config('session.table', 'sessions'))->insert([
        'id' => 'sess-to-revoke-1',
        'user_id' => $user->id,
        'ip_address' => '127.0.0.1',
        'user_agent' => 'TestBrowser',
        'payload' => 'payload',
        'last_activity' => now()->timestamp,
    ]);
    $user->setRememberToken('old-remember-token');
    $user->save();

    $verifiedCacheKey = ApiKeyService::verifiedCacheKey(
        $key['apiKey']->type,
        $key['apiKey']->identifier,
        $key['apiKey']->token_hash,
    );
    expect(Cache::get($verifiedCacheKey))->toBeArray();

    $this->withToken($key['plainTextToken'])
        ->putJson('/api/v1/client/account/password', [
            'current_password' => 'password',
            'password' => 'NewStrongPassword!99',
            'password_confirmation' => 'NewStrongPassword!99',
        ])
        ->assertOk();

    $refreshedUser = $user->fresh();
    expect(Hash::check('NewStrongPassword!99', $refreshedUser->password))->toBeTrue()
        ->and($refreshedUser->remember_token)->not->toBe('old-remember-token')
        ->and(DB::table(config('session.table', 'sessions'))->where('user_id', $user->id)->count())->toBe(0)
        ->and(Cache::get($verifiedCacheKey))->toBeNull();

    // Key lifecycle.
    $created = $this->withToken($key['plainTextToken'])
        ->postJson('/api/v1/client/account/api-keys', [
            'name' => 'Subordinate Token',
            'permissions' => ['account.read'],
        ])
        ->assertCreated();

    $subKeyId = $created->json('attributes.id');

    $this->withToken($key['plainTextToken'])
        ->getJson("/api/v1/client/account/api-keys/{$subKeyId}")
        ->assertOk()
        ->assertJsonPath('attributes.name', 'Subordinate Token');

    $this->withToken($key['plainTextToken'])
        ->patchJson("/api/v1/client/account/api-keys/{$subKeyId}", [
            'name' => 'Renamed Token',
            'revoked' => true,
        ])
        ->assertOk()
        ->assertJsonPath('attributes.is_revoked', true);

    $this->withToken($key['plainTextToken'])
        ->deleteJson("/api/v1/client/account/api-keys/{$subKeyId}")
        ->assertNoContent();
});

test('client server list supports cursor pagination, eager includes, and power dispatch', function () {
    Http::fake();
    $fixture = clientApiFixture(serverOverrides: ['name' => 'Main Survival']);
    Server::factory()->create([
        'user_id' => $fixture['owner']->id,
        'node_id' => $fixture['node']->id,
        'cargo_id' => $fixture['cargo']->id,
        'allocation_id' => Allocation::factory()->create(['node_id' => $fixture['node']->id])->id,
        'name' => 'Creative Hub',
        'status' => 'offline',
    ]);

    $list = $this->withToken($fixture['token'])
        ->getJson('/api/v1/client/servers?pagination=cursor&per_page=1&include=node,cargo,allocation')
        ->assertOk()
        ->assertJsonPath('meta.pagination.mode', 'cursor')
        ->assertJsonPath('meta.pagination.has_more_pages', true)
        ->assertJsonCount(1, 'data');

    expect($list->json('data.0.attributes.node.fqdn'))->toBe('node.example.com')
        ->and($list->json('data.0.attributes.cargo.name'))->toBe($fixture['cargo']->name);

    $cursor = $list->json('meta.pagination.next_cursor');

    $this->withToken($fixture['token'])
        ->getJson('/api/v1/client/servers?pagination=cursor&per_page=1&cursor='.urlencode($cursor))
        ->assertOk()
        ->assertJsonCount(1, 'data');

    $this->withToken($fixture['token'])
        ->postJson("/api/v1/client/servers/{$fixture['server']->id}/power", ['signal' => 'restart'])
        ->assertOk()
        ->assertJsonPath('object', 'power_action')
        ->assertJsonPath('attributes.ok', true);
});

test('client file endpoints proxy full filesystem lifecycle via daemon', function () {
    Http::fake([
        'https://node.example.com:2800/*' => Http::response([
            'path' => '',
            'entries' => [['name' => 'server.properties', 'type' => 'file', 'size' => 12]],
            'content' => 'motd=Skyport',
        ], 200),
    ]);

    $fixture = clientApiFixture();
    $base = "/api/v1/client/servers/{$fixture['server']->id}/files";

    $this->withToken($fixture['token'])->getJson("{$base}/list")->assertOk();
    $this->withToken($fixture['token'])->getJson("{$base}/contents?path=server.properties")->assertOk();
    $this->withToken($fixture['token'])->putJson("{$base}/contents", ['path' => 'server.properties', 'contents' => 'motd=Updated'])->assertOk();
    $this->withToken($fixture['token'])->postJson("{$base}/create-file", ['path' => '', 'name' => 'notes.txt'])->assertCreated();
    $this->withToken($fixture['token'])->postJson("{$base}/create-folder", ['path' => '', 'name' => 'plugins'])->assertCreated();
    $this->withToken($fixture['token'])->patchJson("{$base}/rename", ['path' => 'notes.txt', 'name' => 'readme.txt'])->assertOk();
    $this->withToken($fixture['token'])->postJson("{$base}/move", ['paths' => ['readme.txt'], 'destination' => 'plugins'])->assertOk();
    $this->withToken($fixture['token'])->postJson("{$base}/copy", ['paths' => ['plugins/readme.txt'], 'destination' => 'backups'])->assertOk();
    $this->withToken($fixture['token'])->patchJson("{$base}/permissions", ['paths' => ['plugins/readme.txt'], 'permissions' => '0644'])->assertOk();
    $this->withToken($fixture['token'])->postJson("{$base}/archive", ['paths' => ['plugins'], 'path' => '', 'name' => 'plugins.tar.gz'])->assertOk();
    $this->withToken($fixture['token'])->postJson("{$base}/extract", ['path' => 'plugins.tar.gz', 'destination' => 'extracted'])->assertOk();
    $this->withToken($fixture['token'])->deleteJson("{$base}/delete", ['paths' => ['plugins.tar.gz']])->assertOk();

    $this->withToken($fixture['token'])
        ->post("{$base}/upload", [
            'path' => 'plugins',
            'file' => UploadedFile::fake()->create('plugin.jar', 16),
        ], ['Accept' => 'application/json'])
        ->assertCreated();
});

test('client backups, databases, allocations, firewall, interconnects, workflows, subusers, and settings endpoints work end to end', function () {
    Http::fake([
        'https://node.example.com:2800/*' => Http::response(['ok' => true], 200),
    ]);

    app()->instance(DatabaseProvisioner::class, new class implements DatabaseProvisioner
    {
        public function testConnection(DatabaseHost $host): void {}

        public function createDatabase(DatabaseHost $host, ServerDatabase $database, string $plainPassword): void {}

        public function rotatePassword(DatabaseHost $host, ServerDatabase $database, string $newPlainPassword): void {}

        public function dropDatabase(DatabaseHost $host, ServerDatabase $database): void {}
    });

    $fixture = clientApiFixture();
    $sid = $fixture['server']->id;
    $token = $fixture['token'];

    // Backups: create, show, guard creating deletion, then complete & delete.
    $backupRes = $this->withToken($token)
        ->postJson("/api/v1/client/servers/{$sid}/backups", ['name' => 'Pre-upgrade'])
        ->assertCreated();
    $backupId = $backupRes->json('attributes.id');

    $this->withToken($token)->getJson("/api/v1/client/servers/{$sid}/backups/{$backupId}")->assertOk();
    $this->withToken($token)->deleteJson("/api/v1/client/servers/{$sid}/backups/{$backupId}")->assertUnprocessable();

    Backup::query()->findOrFail($backupId)->update(['status' => 'completed']);
    $this->withToken($token)->postJson("/api/v1/client/servers/{$sid}/backups/{$backupId}/restore")->assertOk();
    $this->withToken($token)->deleteJson("/api/v1/client/servers/{$sid}/backups/{$backupId}")->assertUnprocessable();
    Backup::query()->findOrFail($backupId)->update(['status' => 'completed']);
    $this->withToken($token)->deleteJson("/api/v1/client/servers/{$sid}/backups/{$backupId}")->assertNoContent();

    // Databases
    $host = DatabaseHost::factory()->create(['node_id' => $fixture['node']->id]);
    $this->withToken($token)->getJson("/api/v1/client/servers/{$sid}/databases/hosts")->assertOk();
    $dbRes = $this->withToken($token)
        ->postJson("/api/v1/client/servers/{$sid}/databases", [
            'database_host_id' => $host->id,
            'database' => 'economy',
            'remote' => '%',
        ])
        ->assertCreated();
    $dbId = $dbRes->json('attributes.id');

    $this->withToken($token)->postJson("/api/v1/client/servers/{$sid}/databases/{$dbId}/rotate-password")->assertOk();
    $this->withToken($token)->deleteJson("/api/v1/client/servers/{$sid}/databases/{$dbId}")->assertNoContent();

    // Allocations
    app(AppSettingsService::class)->setAllocationsEnabled(true);
    app(AppSettingsService::class)->setAllocationsLimit(5);
    $freeAlloc = Allocation::factory()->create(['node_id' => $fixture['node']->id, 'port' => 25566]);
    $this->withToken($token)->postJson("/api/v1/client/servers/{$sid}/networking/allocations")->assertCreated();
    $this->withToken($token)->patchJson("/api/v1/client/servers/{$sid}/networking/allocations/primary", ['allocation_id' => $freeAlloc->id])->assertOk();
    $this->withToken($token)->deleteJson("/api/v1/client/servers/{$sid}/networking/allocations/{$fixture['allocation']->id}")->assertNoContent();

    // Firewall
    $fwRes = $this->withToken($token)
        ->postJson("/api/v1/client/servers/{$sid}/networking/firewall", [
            'direction' => 'inbound',
            'action' => 'allow',
            'protocol' => 'tcp',
            'source' => '10.0.0.0/8',
            'port_start' => 25565,
        ])
        ->assertCreated();
    $fwId = $fwRes->json('attributes.id');
    expect(FirewallRule::query()->find($fwId))->not->toBeNull();
    $this->withToken($token)->deleteJson("/api/v1/client/servers/{$sid}/networking/firewall/{$fwId}")->assertNoContent();

    // Interconnect
    $secondAlloc = Allocation::factory()->create(['node_id' => $fixture['node']->id, 'port' => 25567]);
    $secondServer = Server::factory()->create([
        'user_id' => $fixture['owner']->id,
        'node_id' => $fixture['node']->id,
        'cargo_id' => $fixture['cargo']->id,
        'allocation_id' => $secondAlloc->id,
    ]);

    $icRes = $this->withToken($token)
        ->postJson("/api/v1/client/servers/{$sid}/networking/interconnect", ['name' => 'velocity-mesh'])
        ->assertCreated();
    $icId = $icRes->json('attributes.id');
    expect(Interconnect::query()->find($icId))->not->toBeNull();

    $this->withToken($token)->postJson("/api/v1/client/servers/{$sid}/networking/interconnect/{$icId}/add-server", ['server_id' => $secondServer->id])->assertOk();
    $this->withToken($token)->postJson("/api/v1/client/servers/{$sid}/networking/interconnect/{$icId}/remove-server", ['server_id' => $secondServer->id])->assertOk();
    $this->withToken($token)->deleteJson("/api/v1/client/servers/{$sid}/networking/interconnect/{$icId}")->assertNoContent();

    // Workflows
    $wfRes = $this->withToken($token)
        ->postJson("/api/v1/client/servers/{$sid}/workflows", ['name' => 'Nightly Restart'])
        ->assertCreated();
    $wfId = $wfRes->json('attributes.id');
    expect(Workflow::query()->find($wfId))->not->toBeNull();

    $this->withToken($token)->patchJson("/api/v1/client/servers/{$sid}/workflows/{$wfId}", ['enabled' => true])->assertOk();
    $this->withToken($token)->deleteJson("/api/v1/client/servers/{$sid}/workflows/{$wfId}")->assertNoContent();

    // Subusers
    $invitee = User::factory()->create(['email' => 'ops@example.com']);
    $suRes = $this->withToken($token)
        ->postJson("/api/v1/client/servers/{$sid}/users", [
            'email' => $invitee->email,
            'permissions' => [ServerUser::PERMISSION_BACKUP_READ],
        ])
        ->assertCreated();
    $suId = $suRes->json('attributes.id');

    $this->withToken($token)->patchJson("/api/v1/client/servers/{$sid}/users/{$suId}", ['permissions' => [ServerUser::PERMISSION_BACKUP_READ, ServerUser::PERMISSION_FILE_READ]])->assertOk();
    $this->withToken($token)->deleteJson("/api/v1/client/servers/{$sid}/users/{$suId}")->assertNoContent();

    // Settings
    $this->withToken($token)->getJson("/api/v1/client/servers/{$sid}/settings")
        ->assertOk()
        ->assertJsonPath('attributes.sftp.host', 'node.example.com');

    app(AppSettingsService::class)->setSftpIpMode(AppSettingsService::SFTP_IP_MODE_ALLOCATION_IP);
    $freeAlloc->update(['bind_ip' => '198.51.100.25', 'ip_alias' => null]);

    $this->withToken($token)->getJson("/api/v1/client/servers/{$sid}/settings")
        ->assertOk()
        ->assertJsonPath('attributes.sftp.host', '198.51.100.25');

    $this->withToken($token)->patchJson("/api/v1/client/servers/{$sid}/settings/general", ['name' => 'Renamed Survival'])->assertOk()->assertJsonPath('attributes.name', 'Renamed Survival');
    $this->withToken($token)->patchJson("/api/v1/client/servers/{$sid}/settings/startup", ['docker_image' => 'ghcr.io/skyport/java:21'])->assertOk();
});

test('client api upload only requests overwrite when the key grants file.update', function () {
    Http::fake([
        'https://node.example.com:2800/*' => Http::response(['ok' => true], 200),
    ]);

    $fixture = clientApiFixture();
    $base = "/api/v1/client/servers/{$fixture['server']->id}/files";

    $createOnly = app(ApiKeyService::class)->create($fixture['owner'], ApiKey::TYPE_CLIENT, [
        'name' => 'Create only',
        'permissions' => ['file.create'],
    ]);

    $this->withToken($createOnly['plainTextToken'])
        ->post("{$base}/upload", [
            'path' => 'plugins',
            'file' => UploadedFile::fake()->create('a.jar', 4),
        ], ['Accept' => 'application/json'])
        ->assertCreated();

    Http::assertSent(fn ($request) => str_contains($request->url(), 'name=a.jar')
        && ! str_contains($request->url(), 'overwrite'));

    $createAndUpdate = app(ApiKeyService::class)->create($fixture['owner'], ApiKey::TYPE_CLIENT, [
        'name' => 'Create and update',
        'permissions' => ['file.create', 'file.update'],
    ]);

    $this->withToken($createAndUpdate['plainTextToken'])
        ->post("{$base}/upload", [
            'path' => 'plugins',
            'file' => UploadedFile::fake()->create('b.jar', 4),
        ], ['Accept' => 'application/json'])
        ->assertCreated();

    Http::assertSent(fn ($request) => str_contains($request->url(), 'name=b.jar')
        && str_contains($request->url(), '&overwrite=true'));
});
