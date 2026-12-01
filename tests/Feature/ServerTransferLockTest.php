<?php

use App\Models\Allocation;
use App\Models\Node;
use App\Models\NodeCredential;
use App\Models\Server;
use App\Models\ServerTransfer;
use App\Models\User;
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

    Http::assertNothingSent();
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
