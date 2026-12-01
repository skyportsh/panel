<?php

use App\Models\Allocation;
use App\Models\Cargo;
use App\Models\Interconnect;
use App\Models\Location;
use App\Models\Node;
use App\Models\NodeCredential;
use App\Models\Server;
use App\Models\ServerUser;
use App\Models\User;
use App\Services\ServerConfigurationService;
use Illuminate\Support\Facades\Http;
use Illuminate\Support\Facades\Schema;
use Inertia\Testing\AssertableInertia as Assert;

use function Pest\Laravel\actingAs;
use function Pest\Laravel\delete;
use function Pest\Laravel\get;
use function Pest\Laravel\patch;
use function Pest\Laravel\post;

function serverDependencies(): array
{
    $location = Location::factory()->create();
    $node = Node::factory()->create(['location_id' => $location->id]);

    return [
        'cargo' => Cargo::factory()->create(),
        'node' => $node,
        'allocation' => Allocation::factory()->create(['node_id' => $node->id]),
        'user' => User::factory()->create(),
    ];
}

test('non-admin cannot access admin servers page', function () {
    $user = User::factory()->create(['is_admin' => false]);

    actingAs($user);

    get('/admin/servers')->assertForbidden();
});

test('admin can access servers page', function () {
    $admin = User::factory()->create(['is_admin' => true]);
    $dependencies = serverDependencies();
    $server = Server::factory()->create([
        'cargo_id' => $dependencies['cargo']->id,
        'allocation_id' => $dependencies['allocation']->id,
        'node_id' => $dependencies['node']->id,
        'user_id' => $dependencies['user']->id,
    ]);

    actingAs($admin);

    get('/admin/servers')
        ->assertOk()
        ->assertInertia(fn (Assert $page) => $page
            ->component('admin/servers')
            ->has('servers.data', 1)
            ->where('servers.data.0.name', $server->name)
            ->where('servers.data.0.user.name', $dependencies['user']->name)
            ->where('servers.data.0.node.name', $dependencies['node']->name)
            ->where('servers.data.0.cargo.name', $dependencies['cargo']->name)
            ->where('servers.data.0.allocation.port', $dependencies['allocation']->port)
            ->has('users', 2)
            ->has('nodes', 1)
            ->has('allocations', 1)
            ->has('cargo', 1)
            ->has('filters'));
});

test('admin servers page renders with empty data when server tables are unavailable', function () {
    $admin = User::factory()->create(['is_admin' => true]);

    Schema::drop('server_transfers');
    Schema::drop('servers');
    Schema::drop('allocations');

    actingAs($admin);

    get('/admin/servers')
        ->assertOk()
        ->assertInertia(fn (Assert $page) => $page
            ->component('admin/servers')
            ->has('servers.data', 0)
            ->has('users', 1)
            ->has('nodes', 0)
            ->has('allocations', 0)
            ->has('cargo', 0)
            ->where('filters.search', ''));
});

test('admin can search servers', function () {
    $admin = User::factory()->create(['is_admin' => true]);
    $dependencies = serverDependencies();

    Server::factory()->create([
        'cargo_id' => $dependencies['cargo']->id,
        'allocation_id' => $dependencies['allocation']->id,
        'name' => 'Paper Survival',
        'node_id' => $dependencies['node']->id,
        'user_id' => $dependencies['user']->id,
    ]);
    Server::factory()->create([
        'cargo_id' => $dependencies['cargo']->id,
        'allocation_id' => Allocation::factory()->create(['node_id' => $dependencies['node']->id])->id,
        'name' => 'Velocity Proxy',
        'node_id' => $dependencies['node']->id,
        'user_id' => $dependencies['user']->id,
    ]);

    actingAs($admin);

    get('/admin/servers?search=Paper')
        ->assertOk()
        ->assertInertia(fn (Assert $page) => $page
            ->has('servers.data', 1)
            ->where('servers.data.0.name', 'Paper Survival'));
});

test('admin servers page still renders when a server allocation has been removed', function () {
    $admin = User::factory()->create(['is_admin' => true]);
    $dependencies = serverDependencies();
    $server = Server::factory()->create([
        'cargo_id' => $dependencies['cargo']->id,
        'allocation_id' => $dependencies['allocation']->id,
        'node_id' => $dependencies['node']->id,
        'user_id' => $dependencies['user']->id,
    ]);

    $dependencies['allocation']->delete();

    actingAs($admin);

    get('/admin/servers')
        ->assertOk()
        ->assertInertia(fn (Assert $page) => $page
            ->where('servers.data.0.id', $server->id)
            ->where('servers.data.0.allocation', null));
});

test('admin servers page paginates results', function () {
    $admin = User::factory()->create(['is_admin' => true]);
    $dependencies = serverDependencies();

    foreach (range(1, 11) as $number) {
        Server::factory()->create([
            'cargo_id' => $dependencies['cargo']->id,
            'allocation_id' => Allocation::factory()->create([
                'node_id' => $dependencies['node']->id,
            ])->id,
            'name' => "Server {$number}",
            'node_id' => $dependencies['node']->id,
            'updated_at' => now()->subMinutes(20 - $number),
            'user_id' => $dependencies['user']->id,
        ]);
    }

    actingAs($admin);

    get('/admin/servers?page=2')
        ->assertOk()
        ->assertInertia(fn (Assert $page) => $page
            ->where('servers.current_page', 2)
            ->where('servers.last_page', 2)
            ->where('servers.total', 11)
            ->has('servers.data', 1)
            ->where('servers.data.0.name', 'Server 1'));
});

test('admin can create a server and push it to skyportd', function () {
    Http::fake([
        'http://node.example.com:2800/api/daemon/servers/sync' => Http::response([
            'ok' => true,
        ]),
    ]);

    $admin = User::factory()->create(['is_admin' => true]);
    $dependencies = serverDependencies();
    $dependencies['node']->forceFill([
        'daemon_uuid' => '550e8400-e29b-41d4-a716-446655440000',
        'daemon_port' => 2800,
        'fqdn' => 'node.example.com',
        'last_seen_at' => now(),
        'status' => 'enrolled',
        'use_ssl' => false,
    ])->save();
    NodeCredential::factory()->create([
        'daemon_callback_token' => 'callback-token',
        'node_id' => $dependencies['node']->id,
    ]);

    actingAs($admin);

    post('/admin/servers', [
        'name' => 'Paper Survival',
        'user_id' => $dependencies['user']->id,
        'node_id' => $dependencies['node']->id,
        'cargo_id' => $dependencies['cargo']->id,
        'allocation_id' => $dependencies['allocation']->id,
        'memory_mib' => 4096,
        'cpu_limit' => 200,
        'disk_mib' => 20480,
        'backup_limit' => 2,
        'database_limit' => 4,
    ])
        ->assertRedirect()
        ->assertSessionHas('success', 'Server created. skyportd saved the server state.');

    $server = Server::query()->where('name', 'Paper Survival')->first();

    expect($server)->not->toBeNull();
    expect($server?->user_id)->toBe($dependencies['user']->id);
    expect($server?->node_id)->toBe($dependencies['node']->id);
    expect($server?->cargo_id)->toBe($dependencies['cargo']->id);
    expect($server?->allocation_id)->toBe($dependencies['allocation']->id);
    expect($server?->backup_limit)->toBe(2);
    expect($server?->database_limit)->toBe(4);
    expect($server?->status)->toBe('installing');
    expect($dependencies['allocation']->fresh()?->server_id)->toBe($server?->id);

    Http::assertSent(function ($request) use ($server) {
        return $request->url() === 'http://node.example.com:2800/api/daemon/servers/sync'
            && $request->hasHeader('Authorization', 'Bearer callback-token')
            && $request['uuid'] === '550e8400-e29b-41d4-a716-446655440000'
            && $request['server']['id'] === $server?->id
            && $request['server']['allocation']['port'] === $server?->allocation?->port
            && $request['server']['cargo']['startup_command'] === './start.sh';
    });
});

test('admin can download an install log from skyportd', function () {
    Http::fake([
        'http://node.example.com:2800/api/daemon/servers/1/install-log*' => Http::response(
            "[system] Preparing volume directory...\n[install] Downloading files...\n",
            200,
            ['Content-Type' => 'text/plain; charset=utf-8'],
        ),
    ]);

    $admin = User::factory()->create(['is_admin' => true]);
    $dependencies = serverDependencies();
    $dependencies['node']->forceFill([
        'daemon_uuid' => '550e8400-e29b-41d4-a716-446655440001',
        'daemon_port' => 2800,
        'fqdn' => 'node.example.com',
        'use_ssl' => false,
    ])->save();
    NodeCredential::factory()->create([
        'daemon_callback_token' => 'callback-token',
        'node_id' => $dependencies['node']->id,
    ]);
    $server = Server::factory()->create([
        'cargo_id' => $dependencies['cargo']->id,
        'allocation_id' => $dependencies['allocation']->id,
        'last_error' => 'Installation failed with exit code 2.',
        'node_id' => $dependencies['node']->id,
        'status' => 'install_failed',
        'user_id' => $dependencies['user']->id,
    ]);

    actingAs($admin);

    $response = get("/admin/servers/{$server->id}/install-log");

    $response->assertSuccessful();
    expect($response->streamedContent())->toContain('[install] Downloading files...');
    $response->assertHeader('content-type', 'text/plain; charset=utf-8');

    Http::assertSent(function ($request) use ($server) {
        return $request->method() === 'GET'
            && str_contains($request->url(), "http://node.example.com:2800/api/daemon/servers/{$server->id}/install-log")
            && $request->hasHeader('Authorization', 'Bearer callback-token')
            && $request['uuid'] === '550e8400-e29b-41d4-a716-446655440001'
            && $request['panel_version'] === config('app.version')
            && (int) $request['protocol_version'] === config('app.protocol_version');
    });
});

test('admin can request a server reinstall', function () {
    Http::fake([
        'http://node.example.com:2800/api/daemon/servers/*/power' => Http::response([
            'ok' => true,
        ]),
    ]);

    $admin = User::factory()->create(['is_admin' => true]);
    $dependencies = serverDependencies();
    $dependencies['node']->forceFill([
        'daemon_uuid' => '550e8400-e29b-41d4-a716-446655440002',
        'daemon_port' => 2800,
        'fqdn' => 'node.example.com',
        'use_ssl' => false,
    ])->save();
    NodeCredential::factory()->create([
        'daemon_callback_token' => 'callback-token',
        'node_id' => $dependencies['node']->id,
    ]);
    $server = Server::factory()->create([
        'cargo_id' => $dependencies['cargo']->id,
        'allocation_id' => $dependencies['allocation']->id,
        'node_id' => $dependencies['node']->id,
        'status' => 'install_failed',
        'user_id' => $dependencies['user']->id,
    ]);

    actingAs($admin);

    post("/admin/servers/{$server->id}/reinstall")
        ->assertRedirect()
        ->assertSessionHas(
            'success',
            'Server reinstall requested. skyportd will clear the server files and install it again.',
        );

    Http::assertSent(function ($request) use ($server) {
        return $request->method() === 'POST'
            && $request->url() === "http://node.example.com:2800/api/daemon/servers/{$server->id}/power"
            && $request->hasHeader('Authorization', 'Bearer callback-token')
            && $request['signal'] === 'reinstall'
            && $request['uuid'] === '550e8400-e29b-41d4-a716-446655440002';
    });
});

test('admin can update a server on the same node and sync new limits to skyportd', function () {
    Http::fake([
        'http://node.example.com:2800/api/daemon/servers/sync' => Http::response([
            'ok' => true,
        ]),
    ]);

    $admin = User::factory()->create(['is_admin' => true]);
    $dependencies = serverDependencies();
    $dependencies['node']->forceFill([
        'daemon_uuid' => '550e8400-e29b-41d4-a716-446655440001',
        'daemon_port' => 2800,
        'fqdn' => 'node.example.com',
        'use_ssl' => false,
    ])->save();
    NodeCredential::factory()->create([
        'daemon_callback_token' => 'callback-token',
        'node_id' => $dependencies['node']->id,
    ]);
    $server = Server::factory()->create([
        'cargo_id' => $dependencies['cargo']->id,
        'allocation_id' => $dependencies['allocation']->id,
        'node_id' => $dependencies['node']->id,
        'user_id' => $dependencies['user']->id,
    ]);
    $newUser = User::factory()->create();
    $newAllocation = Allocation::factory()->create(['node_id' => $dependencies['node']->id]);

    actingAs($admin);

    patch("/admin/servers/{$server->id}", [
        'name' => 'Updated Survival',
        'user_id' => $newUser->id,
        'node_id' => $dependencies['node']->id,
        'cargo_id' => $dependencies['cargo']->id,
        'allocation_id' => $newAllocation->id,
        'memory_mib' => 8192,
        'cpu_limit' => 0,
        'disk_mib' => 40960,
    ])
        ->assertRedirect()
        ->assertSessionHas('success', 'Server updated. skyportd saved the new server state.');

    $server->refresh();

    expect($server->name)->toBe('Updated Survival');
    expect($server->user_id)->toBe($newUser->id);
    expect($server->node_id)->toBe($dependencies['node']->id);
    expect($server->cargo_id)->toBe($dependencies['cargo']->id);
    expect($server->allocation_id)->toBe($newAllocation->id);
    expect($newAllocation->fresh()?->server_id)->toBe($server->id);
    expect($dependencies['allocation']->fresh()?->server_id)->toBeNull();
    expect($server->memory_mib)->toBe(8192);
    expect($server->cpu_limit)->toBe(0);
    expect($server->disk_mib)->toBe(40960);

    Http::assertSent(function ($request) use ($server, $newAllocation) {
        return $request->method() === 'POST'
            && $request->url() === 'http://node.example.com:2800/api/daemon/servers/sync'
            && $request->hasHeader('Authorization', 'Bearer callback-token')
            && $request['uuid'] === '550e8400-e29b-41d4-a716-446655440001'
            && $request['server']['id'] === $server->id
            && $request['server']['limits']['memory_mib'] === 8192
            && $request['server']['allocation']['id'] === $newAllocation->id;
    });
});

test('admin cannot change a server node or cargo after creation', function () {
    Http::fake();

    $admin = User::factory()->create(['is_admin' => true]);
    $dependencies = serverDependencies();
    $otherDependencies = serverDependencies();
    $server = Server::factory()->create([
        'cargo_id' => $dependencies['cargo']->id,
        'allocation_id' => $dependencies['allocation']->id,
        'node_id' => $dependencies['node']->id,
        'user_id' => $dependencies['user']->id,
    ]);

    actingAs($admin);

    patch("/admin/servers/{$server->id}", [
        'name' => 'Updated Survival',
        'user_id' => $dependencies['user']->id,
        'node_id' => $otherDependencies['node']->id,
        'cargo_id' => $otherDependencies['cargo']->id,
        'allocation_id' => $dependencies['allocation']->id,
        'memory_mib' => 8192,
        'cpu_limit' => 0,
        'disk_mib' => 40960,
    ])
        ->assertSessionHasErrors([
            'node_id' => 'The node cannot be changed after the server is created.',
            'cargo_id' => 'The cargo cannot be changed after the server is created.',
        ]);

    Http::assertNothingSent();
});

test('admin can delete a server and remove it from skyportd', function () {
    Http::fake([
        'http://node.example.com:2800/api/daemon/servers/*' => Http::response([
            'ok' => true,
        ]),
    ]);

    $admin = User::factory()->create(['is_admin' => true]);
    $dependencies = serverDependencies();
    $dependencies['node']->forceFill([
        'daemon_uuid' => '550e8400-e29b-41d4-a716-446655440003',
        'daemon_port' => 2800,
        'fqdn' => 'node.example.com',
        'use_ssl' => false,
    ])->save();
    NodeCredential::factory()->create([
        'daemon_callback_token' => 'callback-token',
        'node_id' => $dependencies['node']->id,
    ]);
    $server = Server::factory()->create([
        'cargo_id' => $dependencies['cargo']->id,
        'allocation_id' => $dependencies['allocation']->id,
        'node_id' => $dependencies['node']->id,
        'user_id' => $dependencies['user']->id,
    ]);

    actingAs($admin);

    delete("/admin/servers/{$server->id}")
        ->assertRedirect()
        ->assertSessionHas('success', 'Server deleted. skyportd removed the server state.');

    expect(Server::find($server->id))->toBeNull();

    Http::assertSent(function ($request) use ($server) {
        return $request->method() === 'DELETE'
            && $request->url() === "http://node.example.com:2800/api/daemon/servers/{$server->id}"
            && $request->hasHeader('Authorization', 'Bearer callback-token')
            && $request['uuid'] === '550e8400-e29b-41d4-a716-446655440003'
            && $request['purge_volume'] === true;
    });
});

test('admin can bulk delete servers', function () {
    $admin = User::factory()->create(['is_admin' => true]);
    $dependencies = serverDependencies();
    $servers = collect([
        Server::factory()->create([
            'cargo_id' => $dependencies['cargo']->id,
            'allocation_id' => $dependencies['allocation']->id,
            'node_id' => $dependencies['node']->id,
            'user_id' => $dependencies['user']->id,
        ]),
        Server::factory()->create([
            'cargo_id' => $dependencies['cargo']->id,
            'allocation_id' => Allocation::factory()->create(['node_id' => $dependencies['node']->id])->id,
            'node_id' => $dependencies['node']->id,
            'user_id' => $dependencies['user']->id,
        ]),
    ]);

    actingAs($admin);

    delete('/admin/servers/bulk-destroy', [
        'ids' => $servers->pluck('id')->all(),
    ])->assertRedirect();

    expect(Server::query()->count())->toBe(0);
});

test('admin cannot assign an allocation already claimed via allocations.server_id on store or update', function () {
    Http::fake();

    $admin = User::factory()->create(['is_admin' => true]);
    $dependencies = serverDependencies();
    $dependencies['node']->forceFill([
        'daemon_uuid' => '550e8400-e29b-41d4-a716-446655440010',
        'daemon_port' => 2800,
        'fqdn' => 'node.example.com',
        'last_seen_at' => now(),
        'status' => 'enrolled',
        'use_ssl' => false,
    ])->save();

    $ownerServer = Server::factory()->create([
        'cargo_id' => $dependencies['cargo']->id,
        'allocation_id' => $dependencies['allocation']->id,
        'node_id' => $dependencies['node']->id,
        'user_id' => $dependencies['user']->id,
    ]);
    $dependencies['allocation']->update(['server_id' => $ownerServer->id]);

    $extraAllocation = Allocation::factory()->create([
        'node_id' => $dependencies['node']->id,
        'server_id' => $ownerServer->id,
    ]);

    $otherAllocation = Allocation::factory()->create([
        'node_id' => $dependencies['node']->id,
    ]);
    $otherServer = Server::factory()->create([
        'cargo_id' => $dependencies['cargo']->id,
        'allocation_id' => $otherAllocation->id,
        'node_id' => $dependencies['node']->id,
        'user_id' => $dependencies['user']->id,
    ]);
    $otherAllocation->update(['server_id' => $otherServer->id]);

    actingAs($admin);

    post('/admin/servers', [
        'name' => 'Hijack Store',
        'user_id' => $dependencies['user']->id,
        'node_id' => $dependencies['node']->id,
        'cargo_id' => $dependencies['cargo']->id,
        'allocation_id' => $extraAllocation->id,
        'memory_mib' => 2048,
        'cpu_limit' => 100,
        'disk_mib' => 10240,
    ])->assertUnprocessable();

    patch("/admin/servers/{$otherServer->id}", [
        'name' => $otherServer->name,
        'user_id' => $otherServer->user_id,
        'node_id' => $otherServer->node_id,
        'cargo_id' => $otherServer->cargo_id,
        'allocation_id' => $extraAllocation->id,
        'memory_mib' => $otherServer->memory_mib,
        'cpu_limit' => $otherServer->cpu_limit,
        'disk_mib' => $otherServer->disk_mib,
    ])->assertUnprocessable();

    expect($otherServer->fresh()?->allocation_id)->toBe($otherAllocation->id);
    expect($extraAllocation->fresh()?->server_id)->toBe($ownerServer->id);
});

test('admin cannot assign an allocation held via servers.allocation_id even when allocations.server_id is null', function () {
    Http::fake();

    $admin = User::factory()->create(['is_admin' => true]);
    $dependencies = serverDependencies();
    $dependencies['node']->forceFill([
        'daemon_uuid' => '550e8400-e29b-41d4-a716-446655440011',
        'daemon_port' => 2800,
        'fqdn' => 'node.example.com',
        'last_seen_at' => now(),
        'status' => 'enrolled',
        'use_ssl' => false,
    ])->save();

    Server::factory()->create([
        'cargo_id' => $dependencies['cargo']->id,
        'allocation_id' => $dependencies['allocation']->id,
        'node_id' => $dependencies['node']->id,
        'user_id' => $dependencies['user']->id,
    ]);
    // Explicitly keep allocations.server_id null (pre-migration legacy state)
    $dependencies['allocation']->update(['server_id' => null]);

    actingAs($admin);

    post('/admin/servers', [
        'name' => 'Duplicate Primary',
        'user_id' => $dependencies['user']->id,
        'node_id' => $dependencies['node']->id,
        'cargo_id' => $dependencies['cargo']->id,
        'allocation_id' => $dependencies['allocation']->id,
        'memory_mib' => 2048,
        'cpu_limit' => 100,
        'disk_mib' => 10240,
    ])->assertUnprocessable();
});

test('admin cannot transfer a server to an allocation already assigned via allocations.server_id', function () {
    Http::fake();

    $admin = User::factory()->create(['is_admin' => true]);
    $sourceDeps = serverDependencies();
    $targetDeps = serverDependencies();

    $server = Server::factory()->create([
        'cargo_id' => $sourceDeps['cargo']->id,
        'allocation_id' => $sourceDeps['allocation']->id,
        'node_id' => $sourceDeps['node']->id,
        'user_id' => $sourceDeps['user']->id,
        'status' => 'offline',
    ]);

    $targetOwner = Server::factory()->create([
        'cargo_id' => $targetDeps['cargo']->id,
        'allocation_id' => $targetDeps['allocation']->id,
        'node_id' => $targetDeps['node']->id,
        'user_id' => $targetDeps['user']->id,
    ]);
    $occupiedExtra = Allocation::factory()->create([
        'node_id' => $targetDeps['node']->id,
        'server_id' => $targetOwner->id,
    ]);

    actingAs($admin);

    post("/admin/servers/{$server->id}/transfer", [
        'target_node_id' => $targetDeps['node']->id,
        'target_allocation_id' => $occupiedExtra->id,
    ])->assertUnprocessable();
});

test('admin servers page reports server_id for extra allocations assigned via allocations.server_id', function () {
    $admin = User::factory()->create(['is_admin' => true]);
    $dependencies = serverDependencies();
    $server = Server::factory()->create([
        'cargo_id' => $dependencies['cargo']->id,
        'allocation_id' => $dependencies['allocation']->id,
        'node_id' => $dependencies['node']->id,
        'user_id' => $dependencies['user']->id,
    ]);
    $dependencies['allocation']->update(['server_id' => $server->id]);

    $extra = Allocation::factory()->create([
        'node_id' => $dependencies['node']->id,
        'server_id' => $server->id,
        'port' => $dependencies['allocation']->port + 1,
    ]);

    actingAs($admin);

    get('/admin/servers')
        ->assertOk()
        ->assertInertia(fn (Assert $page) => $page
            ->where('allocations.1.id', $extra->id)
            ->where('allocations.1.server_id', $server->id));
});

test('reconciliation migration resolves duplicate primary allocations deterministically and keeps servers editable', function () {
    Http::fake();

    $admin = User::factory()->create(['is_admin' => true]);
    $dependencies = serverDependencies();

    // Duplicate pair 1: allocation.server_id already matches higher-id server -> higher-id wins.
    $sharedA = $dependencies['allocation'];
    $serverA1 = Server::factory()->create([
        'cargo_id' => $dependencies['cargo']->id,
        'allocation_id' => $sharedA->id,
        'node_id' => $dependencies['node']->id,
        'user_id' => $dependencies['user']->id,
    ]);
    $serverA2 = Server::factory()->create([
        'cargo_id' => $dependencies['cargo']->id,
        'allocation_id' => $sharedA->id,
        'node_id' => $dependencies['node']->id,
        'user_id' => $dependencies['user']->id,
    ]);
    $sharedA->update(['server_id' => $serverA2->id]);

    // Duplicate pair 2: allocation.server_id is null/stale -> lowest-id server wins.
    $sharedB = Allocation::factory()->create([
        'node_id' => $dependencies['node']->id,
        'server_id' => null,
    ]);
    $serverB1 = Server::factory()->create([
        'cargo_id' => $dependencies['cargo']->id,
        'allocation_id' => $sharedB->id,
        'node_id' => $dependencies['node']->id,
        'user_id' => $dependencies['user']->id,
    ]);
    $serverB2 = Server::factory()->create([
        'cargo_id' => $dependencies['cargo']->id,
        'allocation_id' => $sharedB->id,
        'node_id' => $dependencies['node']->id,
        'user_id' => $dependencies['user']->id,
    ]);

    $migration = require database_path('migrations/2026_11_22_000000_sync_primary_allocation_server_ids.php');
    $migration->up();

    // Pair 1: serverA2 wins, serverA1 cleared.
    expect($serverA2->fresh()?->allocation_id)->toBe($sharedA->id);
    expect($serverA1->fresh()?->allocation_id)->toBeNull();
    expect($sharedA->fresh()?->server_id)->toBe($serverA2->id);

    // Pair 2: serverB1 wins, serverB2 cleared.
    expect($serverB1->fresh()?->allocation_id)->toBe($sharedB->id);
    expect($serverB2->fresh()?->allocation_id)->toBeNull();
    expect($sharedB->fresh()?->server_id)->toBe($serverB1->id);

    // Winner can be saved in admin UI keeping its allocation; loser can be reassigned a free allocation.
    $freeAllocation = Allocation::factory()->create([
        'node_id' => $dependencies['node']->id,
        'server_id' => null,
    ]);

    actingAs($admin);

    patch("/admin/servers/{$serverA2->id}", [
        'name' => 'Winner Updated',
        'user_id' => $serverA2->user_id,
        'node_id' => $serverA2->node_id,
        'cargo_id' => $serverA2->cargo_id,
        'allocation_id' => $sharedA->id,
        'memory_mib' => $serverA2->memory_mib,
        'cpu_limit' => $serverA2->cpu_limit,
        'disk_mib' => $serverA2->disk_mib,
    ])->assertRedirect();

    patch("/admin/servers/{$serverA1->id}", [
        'name' => 'Loser Reassigned',
        'user_id' => $serverA1->user_id,
        'node_id' => $serverA1->node_id,
        'cargo_id' => $serverA1->cargo_id,
        'allocation_id' => $freeAllocation->id,
        'memory_mib' => $serverA1->memory_mib,
        'cpu_limit' => $serverA1->cpu_limit,
        'disk_mib' => $serverA1->disk_mib,
    ])->assertRedirect();

    expect($serverA2->fresh()?->name)->toBe('Winner Updated');
    expect($serverA1->fresh()?->allocation_id)->toBe($freeAllocation->id);
    expect($freeAllocation->fresh()?->server_id)->toBe($serverA1->id);
});

function serverCargoPayload(array $dependencies, array $overrides = []): array
{
    $dependencies['cargo']->update([
        'docker_images' => ['Java 21' => 'example/java:21', 'Java 17' => 'example/java:17'],
        'variables' => [
            [
                'name' => 'Server Jar File',
                'env_variable' => 'SERVER_JARFILE',
                'default_value' => 'server.jar',
                'rules' => 'required|regex:/^([\w._-]+)(\.jar|\.zip)$/',
            ],
            [
                'name' => 'Minecraft Version',
                'env_variable' => 'MINECRAFT_VERSION',
                'default_value' => 'latest',
                'rules' => 'nullable|string|max:32',
            ],
        ],
    ]);

    return [
        'name' => 'Paper Survival',
        'user_id' => $dependencies['user']->id,
        'node_id' => $dependencies['node']->id,
        'cargo_id' => $dependencies['cargo']->id,
        'allocation_id' => $dependencies['allocation']->id,
        'memory_mib' => 2048,
        'cpu_limit' => 100,
        'disk_mib' => 10240,
        ...$overrides,
    ];
}

function onlineServerDependencies(): array
{
    $dependencies = serverDependencies();
    $dependencies['node']->forceFill(['status' => 'online', 'last_seen_at' => now()])->save();

    return $dependencies;
}

test('admin can choose the docker image and variables when creating a server', function () {
    Http::fake();
    $dependencies = onlineServerDependencies();
    actingAs(User::factory()->create(['is_admin' => true]));

    post('/admin/servers', serverCargoPayload($dependencies, [
        'docker_image' => 'example/java:17',
        'variables' => ['SERVER_JARFILE' => 'server.jar', 'MINECRAFT_VERSION' => '1.21.4', 'UNKNOWN' => 'x'],
    ]))->assertSessionHasNoErrors();

    $server = Server::query()->sole();

    expect($server->docker_image)->toBe('example/java:17')
        ->and($server->variables)->toBe(['MINECRAFT_VERSION' => '1.21.4']);

    $variables = collect(app(ServerConfigurationService::class)->payload($server)['cargo']['variables'])
        ->pluck('default_value', 'env_variable')
        ->all();

    expect($variables)->toBe(['SERVER_JARFILE' => 'server.jar', 'MINECRAFT_VERSION' => '1.21.4']);
});

test('server creation rejects invalid variables and foreign docker images', function () {
    $dependencies = onlineServerDependencies();
    actingAs(User::factory()->create(['is_admin' => true]));

    post('/admin/servers', serverCargoPayload($dependencies, [
        'docker_image' => 'example/other:1',
        'variables' => ['SERVER_JARFILE' => 'not a jar'],
    ]))->assertSessionHasErrors(['docker_image', 'variables.SERVER_JARFILE']);

    expect(Server::query()->count())->toBe(0);
});

test('admin can change the variables of an existing server', function () {
    Http::fake();
    $dependencies = serverDependencies();
    serverCargoPayload($dependencies);
    $server = Server::factory()->create([
        'cargo_id' => $dependencies['cargo']->id,
        'allocation_id' => $dependencies['allocation']->id,
        'node_id' => $dependencies['node']->id,
        'user_id' => $dependencies['user']->id,
        'variables' => ['MINECRAFT_VERSION' => '1.20.1'],
    ]);
    actingAs(User::factory()->create(['is_admin' => true]));

    patch("/admin/servers/{$server->id}/startup", [
        'variables' => ['SERVER_JARFILE' => 'paper.jar'],
    ])->assertSessionHasNoErrors();

    expect($server->refresh()->variables)->toEqual([
        'MINECRAFT_VERSION' => '1.20.1',
        'SERVER_JARFILE' => 'paper.jar',
    ]);

    patch("/admin/servers/{$server->id}/startup", [
        'variables' => ['MINECRAFT_VERSION' => ''],
    ])->assertSessionHasNoErrors();

    expect($server->refresh()->variables['MINECRAFT_VERSION'])->toBe('');
});

test('reassigning server ownership detaches old owner interconnects, prunes empty ones, removes subusers, and syncs clean payload', function () {
    Http::fake([
        'http://node.example.com:2800/api/daemon/servers/sync' => Http::response([
            'ok' => true,
        ]),
    ]);

    $admin = User::factory()->create(['is_admin' => true]);
    $dependencies = serverDependencies();
    $dependencies['node']->forceFill([
        'daemon_uuid' => '550e8400-e29b-41d4-a716-446655440010',
        'daemon_port' => 2800,
        'fqdn' => 'node.example.com',
        'use_ssl' => false,
    ])->save();
    NodeCredential::factory()->create([
        'daemon_callback_token' => 'callback-token',
        'node_id' => $dependencies['node']->id,
    ]);

    $oldOwner = $dependencies['user'];
    $newOwner = User::factory()->create();
    $subuser = User::factory()->create();

    $server = Server::factory()->create([
        'cargo_id' => $dependencies['cargo']->id,
        'allocation_id' => $dependencies['allocation']->id,
        'node_id' => $dependencies['node']->id,
        'user_id' => $oldOwner->id,
    ]);
    $siblingAllocation = Allocation::factory()->create(['node_id' => $dependencies['node']->id]);
    $siblingServer = Server::factory()->create([
        'cargo_id' => $dependencies['cargo']->id,
        'allocation_id' => $siblingAllocation->id,
        'node_id' => $dependencies['node']->id,
        'user_id' => $oldOwner->id,
    ]);

    $soloInterconnect = Interconnect::factory()->create([
        'user_id' => $oldOwner->id,
        'node_id' => $dependencies['node']->id,
        'name' => 'solo-net',
    ]);
    $soloInterconnect->servers()->attach($server->id);

    $sharedInterconnect = Interconnect::factory()->create([
        'user_id' => $oldOwner->id,
        'node_id' => $dependencies['node']->id,
        'name' => 'shared-net',
    ]);
    $sharedInterconnect->servers()->attach([$server->id, $siblingServer->id]);

    ServerUser::factory()->create([
        'server_id' => $server->id,
        'user_id' => $subuser->id,
        'permissions' => [ServerUser::PERMISSION_CONSOLE, ServerUser::PERMISSION_FILES],
    ]);
    ServerUser::factory()->create([
        'server_id' => $server->id,
        'user_id' => $newOwner->id,
        'permissions' => [ServerUser::PERMISSION_CONSOLE],
    ]);
    ServerUser::factory()->create([
        'server_id' => $server->id,
        'user_id' => null,
        'email' => 'pending-invite@example.com',
        'permissions' => [ServerUser::PERMISSION_CONTROL_CONSOLE],
    ]);

    actingAs($admin);

    patch("/admin/servers/{$server->id}", [
        'name' => $server->name,
        'user_id' => $newOwner->id,
        'node_id' => $dependencies['node']->id,
        'cargo_id' => $dependencies['cargo']->id,
        'allocation_id' => $dependencies['allocation']->id,
        'memory_mib' => $server->memory_mib,
        'cpu_limit' => $server->cpu_limit,
        'disk_mib' => $server->disk_mib,
    ])
        ->assertRedirect()
        ->assertSessionHas('success', 'Server updated. skyportd saved the new server state.');

    $server->refresh();

    expect($server->user_id)->toBe($newOwner->id);
    expect($server->interconnects()->count())->toBe(0);
    expect(Interconnect::query()->find($soloInterconnect->id))->toBeNull();
    expect(Interconnect::query()->find($sharedInterconnect->id))->not->toBeNull();
    expect($sharedInterconnect->servers()->pluck('servers.id')->all())->toBe([$siblingServer->id]);
    expect($server->serverUsers()->count())->toBe(0);

    Http::assertSent(function ($request) use ($server, $newOwner) {
        return $request->method() === 'POST'
            && $request->url() === 'http://node.example.com:2800/api/daemon/servers/sync'
            && $request['server']['id'] === $server->id
            && $request['server']['user']['id'] === $newOwner->id
            && $request['server']['interconnects'] === [];
    });

    actingAs($subuser);
    get("/server/{$server->id}/console")->assertForbidden();
    get("/api/client/servers/{$server->id}/websocket")->assertForbidden();

    actingAs($oldOwner);
    get("/server/{$server->id}/console")->assertForbidden();
    get("/api/client/servers/{$server->id}/websocket")->assertForbidden();

    actingAs($newOwner);
    get("/server/{$server->id}/console")->assertOk();
    get("/api/client/servers/{$server->id}/websocket")->assertOk();
});

test('updating a server without changing ownership preserves interconnects and subusers', function () {
    Http::fake([
        'http://node.example.com:2800/api/daemon/servers/sync' => Http::response([
            'ok' => true,
        ]),
    ]);

    $admin = User::factory()->create(['is_admin' => true]);
    $dependencies = serverDependencies();
    $dependencies['node']->forceFill([
        'daemon_uuid' => '550e8400-e29b-41d4-a716-446655440011',
        'daemon_port' => 2800,
        'fqdn' => 'node.example.com',
        'use_ssl' => false,
    ])->save();
    NodeCredential::factory()->create([
        'daemon_callback_token' => 'callback-token',
        'node_id' => $dependencies['node']->id,
    ]);

    $owner = $dependencies['user'];
    $subuser = User::factory()->create();

    $server = Server::factory()->create([
        'cargo_id' => $dependencies['cargo']->id,
        'allocation_id' => $dependencies['allocation']->id,
        'node_id' => $dependencies['node']->id,
        'user_id' => $owner->id,
    ]);

    $interconnect = Interconnect::factory()->create([
        'user_id' => $owner->id,
        'node_id' => $dependencies['node']->id,
        'name' => 'kept-net',
    ]);
    $interconnect->servers()->attach($server->id);

    ServerUser::factory()->create([
        'server_id' => $server->id,
        'user_id' => $subuser->id,
        'permissions' => [ServerUser::PERMISSION_CONSOLE],
    ]);

    actingAs($admin);

    patch("/admin/servers/{$server->id}", [
        'name' => 'Renamed Server',
        'user_id' => (string) $owner->id,
        'node_id' => $dependencies['node']->id,
        'cargo_id' => $dependencies['cargo']->id,
        'allocation_id' => $dependencies['allocation']->id,
        'memory_mib' => 4096,
        'cpu_limit' => 200,
        'disk_mib' => 20480,
    ])
        ->assertRedirect()
        ->assertSessionHas('success', 'Server updated. skyportd saved the new server state.');

    $server->refresh();

    expect($server->interconnects()->pluck('interconnects.id')->all())->toBe([$interconnect->id]);
    expect($server->serverUsers()->where('user_id', $subuser->id)->exists())->toBeTrue();

    Http::assertSent(function ($request) use ($server, $interconnect) {
        return $request->method() === 'POST'
            && $request->url() === 'http://node.example.com:2800/api/daemon/servers/sync'
            && $request['server']['id'] === $server->id
            && $request['server']['interconnects'] === [
                ['id' => $interconnect->id, 'name' => 'kept-net'],
            ];
    });
});

test('server configuration payload excludes interconnects belonging to another owner or node', function () {
    $dependencies = serverDependencies();
    $otherDependencies = serverDependencies();

    $server = Server::factory()->create([
        'cargo_id' => $dependencies['cargo']->id,
        'allocation_id' => $dependencies['allocation']->id,
        'node_id' => $dependencies['node']->id,
        'user_id' => $dependencies['user']->id,
    ]);

    $foreignOwnerInterconnect = Interconnect::factory()->create([
        'user_id' => $otherDependencies['user']->id,
        'node_id' => $dependencies['node']->id,
        'name' => 'foreign-owner-net',
    ]);
    $foreignNodeInterconnect = Interconnect::factory()->create([
        'user_id' => $dependencies['user']->id,
        'node_id' => $otherDependencies['node']->id,
        'name' => 'foreign-node-net',
    ]);
    $validInterconnect = Interconnect::factory()->create([
        'user_id' => $dependencies['user']->id,
        'node_id' => $dependencies['node']->id,
        'name' => 'valid-net',
    ]);

    $server->interconnects()->attach([
        $foreignOwnerInterconnect->id,
        $foreignNodeInterconnect->id,
        $validInterconnect->id,
    ]);

    $payload = app(ServerConfigurationService::class)->payload($server->fresh());

    expect($payload['interconnects'])->toBe([
        ['id' => $validInterconnect->id, 'name' => 'valid-net'],
    ]);
});

test('reassigning a server with no interconnects or subusers succeeds cleanly', function () {
    Http::fake();

    $admin = User::factory()->create(['is_admin' => true]);
    $dependencies = serverDependencies();
    $newOwner = User::factory()->create();

    $server = Server::factory()->create([
        'cargo_id' => $dependencies['cargo']->id,
        'allocation_id' => $dependencies['allocation']->id,
        'node_id' => $dependencies['node']->id,
        'user_id' => $dependencies['user']->id,
    ]);

    actingAs($admin);

    patch("/admin/servers/{$server->id}", [
        'name' => $server->name,
        'user_id' => $newOwner->id,
        'node_id' => $dependencies['node']->id,
        'cargo_id' => $dependencies['cargo']->id,
        'allocation_id' => $dependencies['allocation']->id,
        'memory_mib' => $server->memory_mib,
        'cpu_limit' => $server->cpu_limit,
        'disk_mib' => $server->disk_mib,
    ])->assertRedirect();

    expect($server->fresh()?->user_id)->toBe($newOwner->id);
    expect($server->interconnects()->count())->toBe(0);
    expect($server->serverUsers()->count())->toBe(0);
});

test('failed ownership update rolls back interconnect and subuser cleanup', function () {
    Http::fake();

    $admin = User::factory()->create(['is_admin' => true]);
    $dependencies = serverDependencies();
    $newOwner = User::factory()->create();
    $subuser = User::factory()->create();

    $server = Server::factory()->create([
        'cargo_id' => $dependencies['cargo']->id,
        'allocation_id' => $dependencies['allocation']->id,
        'node_id' => $dependencies['node']->id,
        'user_id' => $dependencies['user']->id,
    ]);

    $takenAllocation = Allocation::factory()->create(['node_id' => $dependencies['node']->id]);
    $otherServer = Server::factory()->create([
        'cargo_id' => $dependencies['cargo']->id,
        'allocation_id' => $takenAllocation->id,
        'node_id' => $dependencies['node']->id,
        'user_id' => $newOwner->id,
    ]);
    $takenAllocation->update(['server_id' => $otherServer->id]);

    $interconnect = Interconnect::factory()->create([
        'user_id' => $dependencies['user']->id,
        'node_id' => $dependencies['node']->id,
        'name' => 'rollback-net',
    ]);
    $interconnect->servers()->attach($server->id);

    ServerUser::factory()->create([
        'server_id' => $server->id,
        'user_id' => $subuser->id,
        'permissions' => [ServerUser::PERMISSION_CONSOLE],
    ]);

    actingAs($admin);

    patch("/admin/servers/{$server->id}", [
        'name' => $server->name,
        'user_id' => $newOwner->id,
        'node_id' => $dependencies['node']->id,
        'cargo_id' => $dependencies['cargo']->id,
        'allocation_id' => $takenAllocation->id,
        'memory_mib' => $server->memory_mib,
        'cpu_limit' => $server->cpu_limit,
        'disk_mib' => $server->disk_mib,
    ])->assertUnprocessable();

    $server->refresh();

    expect($server->user_id)->toBe($dependencies['user']->id);
    expect($server->interconnects()->pluck('interconnects.id')->all())->toBe([$interconnect->id]);
    expect(Interconnect::query()->find($interconnect->id))->not->toBeNull();
    expect($server->serverUsers()->where('user_id', $subuser->id)->exists())->toBeTrue();
    Http::assertNothingSent();
});

test('admin can add, promote, and remove extra port allocations on an existing server and sync skyportd', function () {
    Http::fake([
        'http://node.example.com:2800/api/daemon/servers/sync' => Http::response(['ok' => true]),
    ]);

    $admin = User::factory()->create(['is_admin' => true]);
    $dependencies = serverDependencies();
    $dependencies['node']->forceFill([
        'daemon_uuid' => '550e8400-e29b-41d4-a716-446655440099',
        'daemon_port' => 2800,
        'fqdn' => 'node.example.com',
        'use_ssl' => false,
    ])->save();
    NodeCredential::factory()->create([
        'daemon_callback_token' => 'callback-token',
        'node_id' => $dependencies['node']->id,
    ]);

    $server = Server::factory()->create([
        'cargo_id' => $dependencies['cargo']->id,
        'allocation_id' => $dependencies['allocation']->id,
        'node_id' => $dependencies['node']->id,
        'user_id' => $dependencies['user']->id,
        'allocation_limit' => 0,
    ]);
    $dependencies['allocation']->update(['server_id' => $server->id]);

    $extraSpecific = Allocation::factory()->create([
        'node_id' => $dependencies['node']->id,
        'port' => $dependencies['allocation']->port + 10,
        'server_id' => null,
    ]);
    $extraAuto = Allocation::factory()->create([
        'node_id' => $dependencies['node']->id,
        'port' => $dependencies['allocation']->port + 20,
        'server_id' => null,
    ]);

    $otherNode = Node::factory()->create(['location_id' => $dependencies['node']->location_id]);
    $foreignAllocation = Allocation::factory()->create(['node_id' => $otherNode->id, 'server_id' => null]);

    actingAs($admin);

    // Admin can add a specific port even when global allocations are disabled and server allocation_limit is 0.
    post("/admin/servers/{$server->id}/allocations", [
        'allocation_id' => $extraSpecific->id,
    ])
        ->assertRedirect()
        ->assertSessionHas('success', 'Allocation added. skyportd saved the new server state.');

    expect($extraSpecific->fresh()?->server_id)->toBe($server->id);

    // Admin can auto-assign the next free allocation on the same node.
    post("/admin/servers/{$server->id}/allocations", [])
        ->assertRedirect()
        ->assertSessionHas('success', 'Allocation added. skyportd saved the new server state.');

    expect($extraAuto->fresh()?->server_id)->toBe($server->id);

    // Reject foreign node allocation.
    post("/admin/servers/{$server->id}/allocations", [
        'allocation_id' => $foreignAllocation->id,
    ])->assertUnprocessable();

    // Admin can promote an extra allocation to primary while keeping the others.
    patch("/admin/servers/{$server->id}/allocations/primary", [
        'allocation_id' => $extraSpecific->id,
    ])
        ->assertRedirect()
        ->assertSessionHas('success', 'Primary allocation updated. skyportd saved the new server state.');

    expect($server->fresh()?->allocation_id)->toBe($extraSpecific->id);

    // Cannot delete primary allocation.
    delete("/admin/servers/{$server->id}/allocations/{$extraSpecific->id}")->assertUnprocessable();

    // Admin can remove an extra allocation.
    delete("/admin/servers/{$server->id}/allocations/{$extraAuto->id}")
        ->assertRedirect()
        ->assertSessionHas('success', 'Allocation released. skyportd saved the new server state.');

    expect($extraAuto->fresh()?->server_id)->toBeNull();

    // Admin clearing allocation_limit on update resets it to null (global setting).
    patch("/admin/servers/{$server->id}", [
        'name' => $server->name,
        'user_id' => $server->user_id,
        'node_id' => $server->node_id,
        'cargo_id' => $server->cargo_id,
        'allocation_id' => $extraSpecific->id,
        'memory_mib' => $server->memory_mib,
        'cpu_limit' => $server->cpu_limit,
        'disk_mib' => $server->disk_mib,
        'allocation_limit' => '',
    ])->assertRedirect();

    expect($server->fresh()?->allocation_limit)->toBeNull();

    Http::assertSent(function ($request) use ($server, $extraSpecific, $dependencies) {
        $ports = collect($request['server']['allocations'] ?? [])->pluck('port')->all();

        return $request->url() === 'http://node.example.com:2800/api/daemon/servers/sync'
            && $request['server']['id'] === $server->id
            && in_array($extraSpecific->port, $ports, true)
            && in_array($dependencies['allocation']->port, $ports, true);
    });
});
