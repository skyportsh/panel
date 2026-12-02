<?php

use App\Models\Allocation;
use App\Models\Node;
use App\Models\NodeCredential;
use App\Models\Server;
use App\Models\ServerTransfer;
use App\Models\ServerUser;
use App\Models\User;
use App\Support\ServerPowerState;
use Illuminate\Http\Client\Request;
use Illuminate\Support\Facades\Http;
use Inertia\Testing\AssertableInertia as Assert;

use function Pest\Laravel\actingAs;

function transferringServerFixture(): array
{
    $owner = User::factory()->create();
    $node = Node::factory()->create([
        'daemon_uuid' => '550e8400-e29b-41d4-a716-446655440201',
        'status' => 'online',
        'last_seen_at' => now(),
    ]);
    NodeCredential::factory()->create([
        'node_id' => $node->id,
        'daemon_callback_token' => 'lock-callback-token',
    ]);
    $targetNode = Node::factory()->create(['location_id' => $node->location_id]);

    $server = Server::factory()->create([
        'user_id' => $owner->id,
        'node_id' => $node->id,
        'status' => 'transferring',
    ]);

    $transfer = ServerTransfer::factory()->create([
        'server_id' => $server->id,
        'source_node_id' => $node->id,
        'target_node_id' => $targetNode->id,
        'target_allocation_id' => Allocation::factory()->create(['node_id' => $targetNode->id])->id,
        'status' => 'transferring',
        'progress' => 63,
    ]);

    return compact('owner', 'server', 'transfer');
}

test('power actions are refused while the server is being transferred', function (string $signal) {
    Http::fake();
    ['owner' => $owner, 'server' => $server] = transferringServerFixture();

    actingAs($owner)
        ->postJson(route('client.servers.power', $server), ['signal' => $signal])
        ->assertUnprocessable()
        ->assertJsonPath('message', 'This server is being transferred to another node. Power actions are unavailable until the transfer completes.');

    Http::assertNotSent(fn (Request $request): bool => str_contains($request->url(), '/api/daemon/'));
})->with(['start', 'restart', 'kill']);

test('console websocket tokens are refused while the server is being transferred', function () {
    ['owner' => $owner, 'server' => $server] = transferringServerFixture();

    actingAs($owner)
        ->getJson(route('client.servers.websocket', $server))
        ->assertUnprocessable()
        ->assertJsonPath('message', 'The console is unavailable while this server is being transferred to another node.');
});

test('server pages share the transfer lock state with the layout', function () {
    ['owner' => $owner, 'server' => $server] = transferringServerFixture();

    actingAs($owner)
        ->get(route('client.servers.console', $server))
        ->assertOk()
        ->assertInertia(fn (Assert $page) => $page
            ->component('server/console')
            ->where('serverTransfer.status', 'transferring')
            ->where('serverTransfer.progress', 63));

    $server->update(['status' => 'offline']);

    actingAs($owner)
        ->get(route('client.servers.console', $server))
        ->assertInertia(fn (Assert $page) => $page->where('serverTransfer', null));
});

test('transfer status endpoint reports progress and releases the lock when done', function () {
    ['owner' => $owner, 'server' => $server, 'transfer' => $transfer] = transferringServerFixture();

    actingAs($owner)
        ->getJson(route('client.servers.transfer', $server))
        ->assertOk()
        ->assertExactJson([
            'transferring' => true,
            'transfer' => ['status' => 'transferring', 'progress' => 63],
        ]);

    $transfer->update(['status' => 'completed', 'progress' => 100]);
    $server->update(['status' => 'offline']);

    actingAs($owner)
        ->getJson(route('client.servers.transfer', $server))
        ->assertOk()
        ->assertExactJson(['transferring' => false, 'transfer' => null]);
});

test('strangers cannot read the transfer status of a server', function () {
    ['server' => $server] = transferringServerFixture();

    actingAs(User::factory()->create())
        ->getJson(route('client.servers.transfer', $server))
        ->assertForbidden();
});

test('reinstall power action is refused while the server is being transferred', function () {
    Http::fake();
    ['owner' => $owner, 'server' => $server] = transferringServerFixture();

    expect(ServerPowerState::mapFor('transferring'))->toBe([
        'start' => false,
        'stop' => false,
        'restart' => false,
        'kill' => false,
        'reinstall' => false,
    ]);

    actingAs($owner)
        ->postJson(route('client.servers.power', $server), ['signal' => 'reinstall'])
        ->assertUnprocessable()
        ->assertJsonPath('message', 'This server is being transferred to another node. Power actions are unavailable until the transfer completes.');

    actingAs(User::factory()->create(['is_admin' => true]))
        ->postJson(route('client.servers.power', $server), ['signal' => 'reinstall'])
        ->assertUnprocessable()
        ->assertJsonPath('message', 'This server is being transferred to another node. Power actions are unavailable until the transfer completes.');

    Http::assertNotSent(fn (Request $request): bool => str_contains($request->url(), '/api/daemon/'));
});

test('all client server pages share serverTransfer while transferring', function (string $routeName, string $component) {
    Http::fake();
    ['owner' => $owner, 'server' => $server] = transferringServerFixture();

    actingAs($owner)
        ->get(route($routeName, $server))
        ->assertOk()
        ->assertInertia(fn (Assert $page) => $page
            ->component($component)
            ->where('serverTransfer.status', 'transferring')
            ->where('serverTransfer.progress', 63));

    $server->update(['status' => 'offline']);

    actingAs($owner)
        ->get(route($routeName, $server))
        ->assertOk()
        ->assertInertia(fn (Assert $page) => $page
            ->component($component)
            ->where('serverTransfer', null));
})->with([
    'files' => ['client.servers.files', 'server/files'],
    'backups' => ['client.servers.backups', 'server/backups'],
    'databases' => ['client.servers.databases', 'server/databases'],
    'settings' => ['client.servers.settings', 'server/settings'],
    'allocations' => ['client.servers.allocations', 'server/networking/allocations'],
    'firewall' => ['client.servers.firewall', 'server/networking/firewall'],
    'workflows' => ['client.servers.workflows', 'server/workflows'],
    'users' => ['client.servers.users', 'server/users'],
    'interconnect' => ['client.servers.interconnect', 'server/networking/interconnect'],
]);

test('subusers receive shared serverTransfer and are blocked from power and websocket actions while transferring', function () {
    Http::fake();
    ['server' => $server] = transferringServerFixture();
    $subuser = User::factory()->create();

    ServerUser::factory()->create([
        'server_id' => $server->id,
        'user_id' => $subuser->id,
        'permissions' => [
            ServerUser::PERMISSION_CONTROL_CONSOLE,
            ServerUser::PERMISSION_CONTROL_START,
            ServerUser::PERMISSION_FILE_READ,
        ],
    ]);

    actingAs($subuser)
        ->get(route('client.servers.console', $server))
        ->assertOk()
        ->assertInertia(fn (Assert $page) => $page
            ->component('server/console')
            ->where('serverTransfer.status', 'transferring')
            ->where('serverTransfer.progress', 63));

    actingAs($subuser)
        ->get(route('client.servers.files', $server))
        ->assertOk()
        ->assertInertia(fn (Assert $page) => $page
            ->component('server/files')
            ->where('serverTransfer.status', 'transferring')
            ->where('serverTransfer.progress', 63));

    actingAs($subuser)
        ->getJson(route('client.servers.transfer', $server))
        ->assertOk()
        ->assertExactJson([
            'transferring' => true,
            'transfer' => ['status' => 'transferring', 'progress' => 63],
        ]);

    actingAs($subuser)
        ->postJson(route('client.servers.power', $server), ['signal' => 'start'])
        ->assertUnprocessable()
        ->assertJsonPath('message', 'This server is being transferred to another node. Power actions are unavailable until the transfer completes.');

    actingAs($subuser)
        ->getJson(route('client.servers.websocket', $server))
        ->assertUnprocessable()
        ->assertJsonPath('message', 'The console is unavailable while this server is being transferred to another node.');

    Http::assertNotSent(fn (Request $request): bool => str_contains($request->url(), '/power'));
});

test('unrelated users get 403 on transfer status and client server pages', function () {
    Http::fake();
    ['server' => $server] = transferringServerFixture();
    $stranger = User::factory()->create();

    actingAs($stranger)
        ->getJson(route('client.servers.transfer', $server))
        ->assertForbidden();

    actingAs($stranger)
        ->postJson(route('client.servers.power', $server), ['signal' => 'start'])
        ->assertForbidden();

    actingAs($stranger)
        ->getJson(route('client.servers.websocket', $server))
        ->assertForbidden();

    foreach ([
        'client.servers.console',
        'client.servers.files',
        'client.servers.backups',
        'client.servers.databases',
        'client.servers.settings',
        'client.servers.allocations',
        'client.servers.firewall',
        'client.servers.workflows',
        'client.servers.users',
        'client.servers.interconnect',
    ] as $routeName) {
        actingAs($stranger)
            ->get(route($routeName, $server))
            ->assertForbidden();
    }

    Http::assertNotSent(fn (Request $request): bool => str_contains($request->url(), '/api/daemon/'));
});

test('transferLockState falls back to archiving at zero progress when server is transferring without an active transfer row', function () {
    $owner = User::factory()->create();
    $node = Node::factory()->create([
        'status' => 'online',
        'last_seen_at' => now(),
    ]);
    $targetNode = Node::factory()->create(['location_id' => $node->location_id]);
    $targetAllocation = Allocation::factory()->create(['node_id' => $targetNode->id]);

    $server = Server::factory()->create([
        'user_id' => $owner->id,
        'node_id' => $node->id,
        'status' => 'transferring',
    ]);

    expect($server->transferLockState())->toBe([
        'status' => 'archiving',
        'progress' => 0,
    ]);

    actingAs($owner)
        ->get(route('client.servers.console', $server))
        ->assertOk()
        ->assertInertia(fn (Assert $page) => $page
            ->where('serverTransfer', ['status' => 'archiving', 'progress' => 0]));

    actingAs($owner)
        ->getJson(route('client.servers.transfer', $server))
        ->assertOk()
        ->assertExactJson([
            'transferring' => true,
            'transfer' => ['status' => 'archiving', 'progress' => 0],
        ]);

    // Terminal transfer rows must not override the fallback.
    foreach (['failed', 'cancelled', 'completed'] as $terminalStatus) {
        ServerTransfer::factory()->create([
            'server_id' => $server->id,
            'source_node_id' => $node->id,
            'target_node_id' => $targetNode->id,
            'target_allocation_id' => $targetAllocation->id,
            'status' => $terminalStatus,
            'progress' => 100,
        ]);
    }

    expect($server->transferLockState())->toBe([
        'status' => 'archiving',
        'progress' => 0,
    ]);

    // An active transfer row takes precedence once created.
    $activeTransfer = ServerTransfer::factory()->create([
        'server_id' => $server->id,
        'source_node_id' => $node->id,
        'target_node_id' => $targetNode->id,
        'target_allocation_id' => $targetAllocation->id,
        'status' => 'extracting',
        'progress' => 88,
    ]);

    expect($server->transferLockState())->toBe([
        'status' => 'extracting',
        'progress' => 88,
    ]);

    // Once the server leaves transferring status, transferLockState returns null even if a stale active row exists.
    $server->update(['status' => 'offline']);
    expect($activeTransfer->fresh()->isActive())->toBeTrue()
        ->and($server->transferLockState())->toBeNull();
});
