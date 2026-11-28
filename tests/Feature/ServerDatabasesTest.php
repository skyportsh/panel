<?php

use App\Contracts\DatabaseProvisioner;
use App\Models\Allocation;
use App\Models\Cargo;
use App\Models\DatabaseHost;
use App\Models\Location;
use App\Models\Node;
use App\Models\NodeCredential;
use App\Models\Server;
use App\Models\ServerDatabase;
use App\Models\ServerUser;
use App\Models\User;
use Illuminate\Support\Facades\Http;
use Inertia\Testing\AssertableInertia as Assert;

use function Pest\Laravel\actingAs;
use function Pest\Laravel\delete;
use function Pest\Laravel\get;
use function Pest\Laravel\mock;
use function Pest\Laravel\post;

function serverDatabaseDependencies(int $databaseLimit = 2): array
{
    $location = Location::factory()->create();
    $node = Node::factory()->create([
        'location_id' => $location->id,
        'fqdn' => 'node.example.com',
        'daemon_port' => 2800,
        'daemon_uuid' => 'node-uuid-db',
        'use_ssl' => false,
        'status' => 'enrolled',
        'last_seen_at' => now(),
    ]);
    NodeCredential::factory()->create([
        'node_id' => $node->id,
        'daemon_callback_token' => 'callback-token',
    ]);
    $cargo = Cargo::factory()->create();
    $allocation = Allocation::factory()->create(['node_id' => $node->id]);
    $owner = User::factory()->create();

    $server = Server::factory()->create([
        'user_id' => $owner->id,
        'node_id' => $node->id,
        'cargo_id' => $cargo->id,
        'allocation_id' => $allocation->id,
        'database_limit' => $databaseLimit,
        'status' => 'running',
    ]);
    $allocation->update(['server_id' => $server->id]);

    $host = DatabaseHost::factory()->create([
        'name' => 'Primary Host',
        'host' => 'db.example.com',
        'port' => 3306,
        'username' => 'skyport_root',
        'password' => 'HostRootSecret1234',
        'node_id' => $node->id,
    ]);

    return [
        'location' => $location,
        'node' => $node,
        'cargo' => $cargo,
        'allocation' => $allocation,
        'owner' => $owner,
        'server' => $server,
        'host' => $host,
    ];
}

test('server owner can view databases page and non-members are forbidden', function () {
    $deps = serverDatabaseDependencies(2);
    $stranger = User::factory()->create();

    actingAs($stranger);
    get("/server/{$deps['server']->id}/databases")->assertForbidden();

    actingAs($deps['owner']);
    get("/server/{$deps['server']->id}/databases")
        ->assertOk()
        ->assertInertia(fn (Assert $page) => $page
            ->component('server/databases')
            ->where('server.database_limit', 2)
            ->where('canViewPassword', true)
            ->has('hosts', 1)
            ->missing('hosts.0.username')
            ->missing('hosts.0.password'));
});

test('server created without database permission cannot create databases', function () {
    Http::fake();
    $admin = User::factory()->create(['is_admin' => true]);
    $deps = serverDatabaseDependencies(0);
    $newAllocation = Allocation::factory()->create(['node_id' => $deps['node']->id]);

    $provisioner = mock(DatabaseProvisioner::class);
    $provisioner->shouldNotReceive('createDatabase');

    actingAs($admin);

    post('/admin/servers', [
        'name' => 'No DB Server',
        'user_id' => $deps['owner']->id,
        'node_id' => $deps['node']->id,
        'cargo_id' => $deps['cargo']->id,
        'allocation_id' => $newAllocation->id,
        'memory_mib' => 1024,
        'cpu_limit' => 100,
        'disk_mib' => 5120,
        'database_limit' => 0,
    ])->assertRedirect();

    $createdServer = Server::query()->where('name', 'No DB Server')->firstOrFail();
    expect($createdServer->database_limit)->toBe(0);

    actingAs($deps['owner']);

    post("/server/{$createdServer->id}/databases", [
        'database' => 'blocked_db',
        'remote' => '%',
        'database_host_id' => $deps['host']->id,
    ])
        ->assertRedirect()
        ->assertSessionHasErrors('database');

    expect(ServerDatabase::query()->where('server_id', $createdServer->id)->count())->toBe(0);
});

test('server owner can create database within limit and cannot exceed quota', function () {
    $deps = serverDatabaseDependencies(1);

    $provisioner = mock(DatabaseProvisioner::class);
    $provisioner->shouldReceive('createDatabase')
        ->once()
        ->withArgs(function (DatabaseHost $host, ServerDatabase $db, string $plainPassword) use ($deps): bool {
            return $host->id === $deps['host']->id
                && $db->database === "s{$deps['server']->id}_players"
                && str_starts_with($db->username, "u{$deps['server']->id}_")
                && $db->remote === '10.0.0.%'
                && strlen($plainPassword) === 24;
        });

    actingAs($deps['owner']);

    post("/server/{$deps['server']->id}/databases", [
        'database' => 'players',
        'remote' => '10.0.0.%',
        'database_host_id' => $deps['host']->id,
    ])
        ->assertRedirect()
        ->assertSessionHas('success', 'Database created.');

    $db = ServerDatabase::query()->where('server_id', $deps['server']->id)->firstOrFail();
    expect($db->name)->toBe('players');
    expect($db->database)->toBe("s{$deps['server']->id}_players");
    expect($db->remote)->toBe('10.0.0.%');
    expect($db->toArray())->not->toHaveKey('password');

    post("/server/{$deps['server']->id}/databases", [
        'database' => 'second_db',
        'remote' => '%',
        'database_host_id' => $deps['host']->id,
    ])
        ->assertRedirect()
        ->assertSessionHasErrors('database');

    expect(ServerDatabase::query()->where('server_id', $deps['server']->id)->count())->toBe(1);
});

test('cannot create database on host assigned to another node or full host', function () {
    $deps = serverDatabaseDependencies(3);
    $otherNode = Node::factory()->create(['location_id' => $deps['location']->id]);
    $otherNodeHost = DatabaseHost::factory()->create(['node_id' => $otherNode->id]);
    $fullHost = DatabaseHost::factory()->create([
        'node_id' => null,
        'max_databases' => 1,
    ]);
    ServerDatabase::factory()->create([
        'database_host_id' => $fullHost->id,
    ]);

    $provisioner = mock(DatabaseProvisioner::class);
    $provisioner->shouldNotReceive('createDatabase');

    actingAs($deps['owner']);

    post("/server/{$deps['server']->id}/databases", [
        'database' => 'wrong_node',
        'remote' => '%',
        'database_host_id' => $otherNodeHost->id,
    ])->assertSessionHasErrors('database_host_id');

    post("/server/{$deps['server']->id}/databases", [
        'database' => 'full_host',
        'remote' => '%',
        'database_host_id' => $fullHost->id,
    ])->assertSessionHasErrors('database_host_id');
});

test('validates database name, remote host, and rolls back sql row when provisioner fails', function () {
    $deps = serverDatabaseDependencies(2);

    $provisioner = mock(DatabaseProvisioner::class);
    $provisioner->shouldReceive('createDatabase')
        ->once()
        ->andThrow(new RuntimeException('Access denied for user skyport_root@10.0.0.5'));

    actingAs($deps['owner']);

    post("/server/{$deps['server']->id}/databases", [
        'database' => 'invalid-name!',
        'remote' => '%',
        'database_host_id' => $deps['host']->id,
    ])->assertSessionHasErrors('database');

    post("/server/{$deps['server']->id}/databases", [
        'database' => 'valid_name',
        'remote' => "bad'remote",
        'database_host_id' => $deps['host']->id,
    ])->assertSessionHasErrors('remote');

    $failureResponse = post("/server/{$deps['server']->id}/databases", [
        'database' => 'valid_name',
        'remote' => '%',
        'database_host_id' => $deps['host']->id,
    ])->assertSessionHasErrors('database');

    expect(session('errors')->first('database'))
        ->not->toContain('skyport_root')
        ->not->toContain('10.0.0.5');

    expect(ServerDatabase::query()->where('server_id', $deps['server']->id)->count())->toBe(0);
});

test('subuser database permissions enforce read, view_password redaction, create, rotate, and delete', function () {
    $deps = serverDatabaseDependencies(2);
    $subuser = User::factory()->create();

    $existing = ServerDatabase::factory()->create([
        'server_id' => $deps['server']->id,
        'database_host_id' => $deps['host']->id,
        'name' => 'core',
        'database' => "s{$deps['server']->id}_core",
        'password' => 'SecretDatabasePassword99',
    ]);

    $serverUser = ServerUser::factory()->create([
        'server_id' => $deps['server']->id,
        'user_id' => $subuser->id,
        'permissions' => [ServerUser::PERMISSION_CONTROL_CONSOLE],
    ]);

    actingAs($subuser);

    get("/server/{$deps['server']->id}/databases")->assertForbidden();
    post("/server/{$deps['server']->id}/databases", [
        'database' => 'sub_db',
        'remote' => '%',
        'database_host_id' => $deps['host']->id,
    ])->assertForbidden();
    post("/server/{$deps['server']->id}/databases/{$existing->id}/rotate-password")->assertForbidden();
    delete("/server/{$deps['server']->id}/databases/{$existing->id}")->assertForbidden();

    // Grant database.read only: password MUST stay redacted
    $serverUser->update(['permissions' => [ServerUser::PERMISSION_DATABASE_READ]]);

    $readResponse = get("/server/{$deps['server']->id}/databases")
        ->assertOk()
        ->assertInertia(fn (Assert $page) => $page
            ->where('canViewPassword', false)
            ->has('databases', 1)
            ->where('databases.0.database', $existing->database)
            ->where('databases.0.password', null));

    expect($readResponse->getContent())->not->toContain('SecretDatabasePassword99');
    expect($readResponse->getContent())->not->toContain('HostRootSecret1234');

    post("/server/{$deps['server']->id}/databases", [
        'database' => 'sub_db',
        'remote' => '%',
        'database_host_id' => $deps['host']->id,
    ])->assertForbidden();
    post("/server/{$deps['server']->id}/databases/{$existing->id}/rotate-password")->assertForbidden();
    delete("/server/{$deps['server']->id}/databases/{$existing->id}")->assertForbidden();

    // Grant database.view_password: password becomes visible
    $serverUser->update([
        'permissions' => [
            ServerUser::PERMISSION_DATABASE_READ,
            ServerUser::PERMISSION_DATABASE_VIEW_PASSWORD,
        ],
    ]);

    get("/server/{$deps['server']->id}/databases")
        ->assertOk()
        ->assertInertia(fn (Assert $page) => $page
            ->where('canViewPassword', true)
            ->where('databases.0.password', 'SecretDatabasePassword99'));

    // Grant database.create, database.update, database.delete
    $provisioner = mock(DatabaseProvisioner::class);
    $provisioner->shouldReceive('createDatabase')->once();
    $provisioner->shouldReceive('rotatePassword')->once();
    $provisioner->shouldReceive('dropDatabase')->once();

    $serverUser->update([
        'permissions' => [
            ServerUser::PERMISSION_DATABASE_READ,
            ServerUser::PERMISSION_DATABASE_CREATE,
            ServerUser::PERMISSION_DATABASE_UPDATE,
            ServerUser::PERMISSION_DATABASE_DELETE,
        ],
    ]);

    post("/server/{$deps['server']->id}/databases", [
        'database' => 'sub_db',
        'remote' => '%',
        'database_host_id' => $deps['host']->id,
    ])->assertRedirect()->assertSessionHas('success', 'Database created.');

    post("/server/{$deps['server']->id}/databases/{$existing->id}/rotate-password")
        ->assertRedirect()
        ->assertSessionHas('success', 'Database password rotated.');

    expect($existing->fresh()->password)->not->toBe('SecretDatabasePassword99');

    delete("/server/{$deps['server']->id}/databases/{$existing->id}")
        ->assertRedirect()
        ->assertSessionHas('success', 'Database deleted.');

    expect(ServerDatabase::query()->find($existing->id))->toBeNull();
});

test('subuser with database.create is still blocked when server database_limit is 0', function () {
    $deps = serverDatabaseDependencies(0);
    $subuser = User::factory()->create();

    ServerUser::factory()->create([
        'server_id' => $deps['server']->id,
        'user_id' => $subuser->id,
        'permissions' => [
            ServerUser::PERMISSION_DATABASE_READ,
            ServerUser::PERMISSION_DATABASE_CREATE,
        ],
    ]);

    $provisioner = mock(DatabaseProvisioner::class);
    $provisioner->shouldNotReceive('createDatabase');

    actingAs($subuser);

    post("/server/{$deps['server']->id}/databases", [
        'database' => 'blocked',
        'remote' => '%',
        'database_host_id' => $deps['host']->id,
    ])->assertSessionHasErrors('database');

    expect(ServerDatabase::query()->where('server_id', $deps['server']->id)->count())->toBe(0);
});

test('cannot rotate or delete a database belonging to another server and keeps row if remote drop fails', function () {
    $deps = serverDatabaseDependencies(2);
    $otherServer = Server::factory()->create([
        'user_id' => $deps['owner']->id,
        'node_id' => $deps['node']->id,
        'cargo_id' => $deps['cargo']->id,
        'allocation_id' => Allocation::factory()->create(['node_id' => $deps['node']->id])->id,
        'database_limit' => 2,
    ]);
    $otherDb = ServerDatabase::factory()->create([
        'server_id' => $otherServer->id,
        'database_host_id' => $deps['host']->id,
    ]);
    $ownDb = ServerDatabase::factory()->create([
        'server_id' => $deps['server']->id,
        'database_host_id' => $deps['host']->id,
    ]);

    actingAs($deps['owner']);

    post("/server/{$deps['server']->id}/databases/{$otherDb->id}/rotate-password")
        ->assertUnprocessable();
    delete("/server/{$deps['server']->id}/databases/{$otherDb->id}")
        ->assertUnprocessable();

    $provisioner = mock(DatabaseProvisioner::class);
    $provisioner->shouldReceive('dropDatabase')
        ->once()
        ->andThrow(new RuntimeException('Database host unreachable'));

    delete("/server/{$deps['server']->id}/databases/{$ownDb->id}")
        ->assertRedirect()
        ->assertSessionHasErrors('database');

    expect(ServerDatabase::query()->find($ownDb->id))->not->toBeNull();
});

test('deleting a server or its owner cleans up remote databases', function () {
    Http::fake();
    $admin = User::factory()->create(['is_admin' => true]);
    $deps = serverDatabaseDependencies(2);

    $serverDb = ServerDatabase::factory()->create([
        'server_id' => $deps['server']->id,
        'database_host_id' => $deps['host']->id,
    ]);

    $secondAllocation = Allocation::factory()->create(['node_id' => $deps['node']->id]);
    $secondServer = Server::factory()->create([
        'user_id' => $deps['owner']->id,
        'node_id' => $deps['node']->id,
        'cargo_id' => $deps['cargo']->id,
        'allocation_id' => $secondAllocation->id,
        'database_limit' => 2,
    ]);
    $secondAllocation->update(['server_id' => $secondServer->id]);

    $secondDb = ServerDatabase::factory()->create([
        'server_id' => $secondServer->id,
        'database_host_id' => $deps['host']->id,
    ]);

    $provisioner = mock(DatabaseProvisioner::class);
    $provisioner->shouldReceive('dropDatabase')
        ->twice()
        ->withArgs(function (DatabaseHost $host, ServerDatabase $db) use ($deps, $serverDb, $secondDb): bool {
            return $host->id === $deps['host']->id
                && in_array($db->id, [$serverDb->id, $secondDb->id], true);
        });

    actingAs($admin);

    delete("/admin/servers/{$deps['server']->id}")
        ->assertRedirect()
        ->assertSessionHas('success', 'Server deleted. skyportd removed the server state.');

    expect(ServerDatabase::query()->find($serverDb->id))->toBeNull();

    delete("/admin/users/{$deps['owner']->id}")
        ->assertRedirect();

    expect(ServerDatabase::query()->find($secondDb->id))->toBeNull();
    expect(User::query()->find($deps['owner']->id))->toBeNull();
});
