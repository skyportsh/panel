<?php

use App\Models\Allocation;
use App\Models\Cargo;
use App\Models\Location;
use App\Models\Node;
use App\Models\NodeCredential;
use App\Models\Server;
use App\Models\ServerTransfer;
use App\Models\User;
use App\Services\ServerTransferService;
use Illuminate\Http\Client\Request;
use Illuminate\Support\Facades\Http;

use function Pest\Laravel\actingAs;
use function Pest\Laravel\mock;
use function Pest\Laravel\post;
use function Pest\Laravel\postJson;

function daemonRuntimeServer(): Server
{
    $location = Location::factory()->create();
    $node = Node::factory()->create([
        'daemon_uuid' => '550e8400-e29b-41d4-a716-446655440000',
        'location_id' => $location->id,
    ]);

    NodeCredential::factory()->create([
        'daemon_secret_hash' => hash('sha256', 'daemon-secret'),
        'node_id' => $node->id,
    ]);

    return Server::factory()->create([
        'allocation_id' => Allocation::factory()->create([
            'node_id' => $node->id,
        ])->id,
        'cargo_id' => Cargo::factory()->create()->id,
        'node_id' => $node->id,
        'status' => 'installing',
        'user_id' => User::factory()->create()->id,
    ]);
}

test('daemon can report an install failure for a server', function () {
    $server = daemonRuntimeServer();

    $response = postJson(
        "/api/daemon/servers/{$server->id}/runtime",
        [
            'uuid' => '550e8400-e29b-41d4-a716-446655440000',
            'version' => config('app.version'),
            'protocol_version' => config('app.protocol_version'),
            'status' => 'install_failed',
            'last_error' => 'Installation failed with exit code 2.',
        ],
        ['Authorization' => 'Bearer daemon-secret'],
    );

    $response->assertSuccessful()->assertJson([
        'ok' => true,
        'server' => [
            'id' => $server->id,
            'last_error' => 'Installation failed with exit code 2.',
            'status' => 'install_failed',
        ],
    ]);

    expect($server->fresh()->status)->toBe('install_failed');
    expect($server->fresh()->last_error)->toBe(
        'Installation failed with exit code 2.',
    );
});

test(
    'daemon can update server runtime state and clear a previous error',
    function () {
        $server = daemonRuntimeServer();
        $server
            ->forceFill([
                'last_error' => 'Server exited before startup completed.',
                'status' => 'offline',
            ])
            ->save();

        postJson(
            "/api/daemon/servers/{$server->id}/runtime",
            [
                'uuid' => '550e8400-e29b-41d4-a716-446655440000',
                'version' => config('app.version'),
                'protocol_version' => config('app.protocol_version'),
                'status' => 'running',
                'last_error' => null,
            ],
            ['Authorization' => 'Bearer daemon-secret'],
        )
            ->assertSuccessful()
            ->assertJson([
                'ok' => true,
                'server' => [
                    'id' => $server->id,
                    'last_error' => null,
                    'status' => 'running',
                ],
            ]);

        expect($server->fresh()->status)->toBe('running');
        expect($server->fresh()->last_error)->toBeNull();
    },
);

test('daemon can record stopping and restarting runtime states', function () {
    $server = daemonRuntimeServer();

    postJson(
        "/api/daemon/servers/{$server->id}/runtime",
        [
            'uuid' => '550e8400-e29b-41d4-a716-446655440000',
            'version' => config('app.version'),
            'protocol_version' => config('app.protocol_version'),
            'status' => 'stopping',
            'last_error' => null,
        ],
        ['Authorization' => 'Bearer daemon-secret'],
    )
        ->assertSuccessful()
        ->assertJsonPath('server.status', 'stopping');

    expect($server->fresh()->status)->toBe('stopping');

    postJson(
        "/api/daemon/servers/{$server->id}/runtime",
        [
            'uuid' => '550e8400-e29b-41d4-a716-446655440000',
            'version' => config('app.version'),
            'protocol_version' => config('app.protocol_version'),
            'status' => 'restarting',
            'last_error' => null,
        ],
        ['Authorization' => 'Bearer daemon-secret'],
    )
        ->assertSuccessful()
        ->assertJsonPath('server.status', 'restarting');

    expect($server->fresh()->status)->toBe('restarting');
});

test(
    'daemon cannot report runtime updates for a server on another node',
    function () {
        $server = daemonRuntimeServer();
        $otherNode = Node::factory()->create([
            'daemon_uuid' => '550e8400-e29b-41d4-a716-446655440001',
        ]);
        NodeCredential::factory()->create([
            'daemon_secret_hash' => hash('sha256', 'other-daemon-secret'),
            'node_id' => $otherNode->id,
        ]);

        postJson(
            "/api/daemon/servers/{$server->id}/runtime",
            [
                'uuid' => '550e8400-e29b-41d4-a716-446655440001',
                'version' => config('app.version'),
                'protocol_version' => config('app.protocol_version'),
                'status' => 'install_failed',
                'last_error' => 'Nope.',
            ],
            ['Authorization' => 'Bearer other-daemon-secret'],
        )
            ->assertUnprocessable()
            ->assertJson([
                'message' => 'The server does not belong to this node.',
            ]);
    },
);

test('replayed completed callback for a cancelled transfer is ignored and does not hijack target allocation', function () {
    Http::fake();

    $sourceServer = daemonRuntimeServer();
    $sourceAllocation = Allocation::query()->findOrFail($sourceServer->allocation_id);
    $sourceAllocation->update(['server_id' => $sourceServer->id]);
    $sourceServer->update(['status' => 'running']);

    $targetNode = Node::factory()->create([
        'daemon_uuid' => '550e8400-e29b-41d4-a716-446655440010',
        'location_id' => $sourceServer->node->location_id,
    ]);
    NodeCredential::factory()->create([
        'daemon_callback_token' => 'target-callback-token',
        'node_id' => $targetNode->id,
    ]);
    $targetAllocation = Allocation::factory()->create([
        'node_id' => $targetNode->id,
    ]);

    // Transfer was cancelled, then the target allocation was assigned to another active server.
    $cancelledTransfer = ServerTransfer::factory()->create([
        'server_id' => $sourceServer->id,
        'source_node_id' => $sourceServer->node_id,
        'target_node_id' => $targetNode->id,
        'target_allocation_id' => $targetAllocation->id,
        'status' => 'cancelled',
        'error' => 'Transfer was cancelled by an administrator.',
        'progress' => 45,
    ]);

    $otherServer = Server::factory()->create([
        'allocation_id' => $targetAllocation->id,
        'cargo_id' => $sourceServer->cargo_id,
        'node_id' => $targetNode->id,
        'status' => 'running',
        'user_id' => $sourceServer->user_id,
    ]);
    $targetAllocation->update(['server_id' => $otherServer->id]);

    postJson(
        "/api/daemon/servers/{$sourceServer->id}/runtime",
        [
            'uuid' => '550e8400-e29b-41d4-a716-446655440000',
            'version' => config('app.version'),
            'protocol_version' => config('app.protocol_version'),
            'transfer_id' => $cancelledTransfer->id,
            'transfer_status' => 'completed',
            'transfer_progress' => 100,
        ],
        ['Authorization' => 'Bearer daemon-secret'],
    )->assertSuccessful();

    $cancelledTransfer->refresh();
    $sourceServer->refresh();
    $targetAllocation->refresh();
    $sourceAllocation->refresh();

    expect($cancelledTransfer->status)->toBe('cancelled');
    expect($cancelledTransfer->progress)->toBe(45);
    expect($cancelledTransfer->error)->toBe('Transfer was cancelled by an administrator.');
    expect($sourceServer->node_id)->toBe($cancelledTransfer->source_node_id);
    expect($sourceServer->allocation_id)->toBe($sourceAllocation->id);
    expect($sourceServer->status)->toBe('running');
    expect($targetAllocation->server_id)->toBe($otherServer->id);
    expect($sourceAllocation->server_id)->toBe($sourceServer->id);

    Http::assertNothingSent();
});

test('replayed completed callback for a cancelled transfer with unassigned target allocation is still ignored', function () {
    Http::fake();

    $sourceServer = daemonRuntimeServer();
    $sourceAllocation = Allocation::query()->findOrFail($sourceServer->allocation_id);
    $sourceAllocation->update(['server_id' => $sourceServer->id]);
    $sourceServer->update(['status' => 'offline']);

    $targetNode = Node::factory()->create([
        'daemon_uuid' => '550e8400-e29b-41d4-a716-446655440011',
        'location_id' => $sourceServer->node->location_id,
    ]);
    NodeCredential::factory()->create([
        'daemon_callback_token' => 'target-callback-token',
        'node_id' => $targetNode->id,
    ]);
    $targetAllocation = Allocation::factory()->create([
        'node_id' => $targetNode->id,
        'server_id' => null,
    ]);

    $cancelledTransfer = ServerTransfer::factory()->create([
        'server_id' => $sourceServer->id,
        'source_node_id' => $sourceServer->node_id,
        'target_node_id' => $targetNode->id,
        'target_allocation_id' => $targetAllocation->id,
        'status' => 'cancelled',
        'error' => 'Transfer was cancelled by an administrator.',
    ]);

    postJson(
        "/api/daemon/servers/{$sourceServer->id}/runtime",
        [
            'uuid' => '550e8400-e29b-41d4-a716-446655440000',
            'version' => config('app.version'),
            'protocol_version' => config('app.protocol_version'),
            'transfer_id' => $cancelledTransfer->id,
            'transfer_status' => 'completed',
            'transfer_progress' => 100,
        ],
        ['Authorization' => 'Bearer daemon-secret'],
    )->assertSuccessful();

    expect($cancelledTransfer->fresh()->status)->toBe('cancelled');
    expect($sourceServer->fresh()->node_id)->toBe($cancelledTransfer->source_node_id);
    expect($sourceServer->fresh()->allocation_id)->toBe($sourceAllocation->id);
    expect($targetAllocation->fresh()->server_id)->toBeNull();

    Http::assertNothingSent();
});

test('replayed progress or failure callbacks cannot resurrect or mutate terminal transfers', function (string $terminalStatus, string $replayedStatus) {
    Http::fake();

    $sourceServer = daemonRuntimeServer();
    $sourceServer->update(['status' => 'running']);

    $targetNode = Node::factory()->create([
        'location_id' => $sourceServer->node->location_id,
    ]);
    $targetAllocation = Allocation::factory()->create([
        'node_id' => $targetNode->id,
    ]);

    $transfer = ServerTransfer::factory()->create([
        'server_id' => $sourceServer->id,
        'source_node_id' => $sourceServer->node_id,
        'target_node_id' => $targetNode->id,
        'target_allocation_id' => $targetAllocation->id,
        'status' => $terminalStatus,
        'progress' => 30,
    ]);

    postJson(
        "/api/daemon/servers/{$sourceServer->id}/runtime",
        [
            'uuid' => '550e8400-e29b-41d4-a716-446655440000',
            'version' => config('app.version'),
            'protocol_version' => config('app.protocol_version'),
            'transfer_id' => $transfer->id,
            'transfer_status' => $replayedStatus,
            'transfer_progress' => 80,
        ],
        ['Authorization' => 'Bearer daemon-secret'],
    )->assertSuccessful();

    expect($transfer->fresh()->status)->toBe($terminalStatus);
    expect($transfer->fresh()->progress)->toBe(30);
    expect($sourceServer->fresh()->status)->toBe('running');

    Http::assertNothingSent();
})->with([
    'cancelled <- archiving' => ['cancelled', 'archiving'],
    'cancelled <- transferring' => ['cancelled', 'transferring'],
    'cancelled <- failed' => ['cancelled', 'failed'],
    'failed <- completed' => ['failed', 'completed'],
    'completed <- failed' => ['completed', 'failed'],
]);

test('active transfer fails cleanly if target allocation was reassigned to another server before completion', function () {
    Http::fake();

    $sourceServer = daemonRuntimeServer();
    $sourceAllocation = Allocation::query()->findOrFail($sourceServer->allocation_id);
    $sourceAllocation->update(['server_id' => $sourceServer->id]);
    $sourceServer->update(['status' => 'transferring']);

    $targetNode = Node::factory()->create([
        'daemon_uuid' => '550e8400-e29b-41d4-a716-446655440012',
        'location_id' => $sourceServer->node->location_id,
    ]);
    NodeCredential::factory()->create([
        'daemon_callback_token' => 'target-callback-token',
        'node_id' => $targetNode->id,
    ]);
    $targetAllocation = Allocation::factory()->create([
        'node_id' => $targetNode->id,
    ]);

    $transfer = ServerTransfer::factory()->create([
        'server_id' => $sourceServer->id,
        'source_node_id' => $sourceServer->node_id,
        'target_node_id' => $targetNode->id,
        'target_allocation_id' => $targetAllocation->id,
        'status' => 'completing',
    ]);

    $otherServer = Server::factory()->create([
        'allocation_id' => $targetAllocation->id,
        'cargo_id' => $sourceServer->cargo_id,
        'node_id' => $targetNode->id,
        'status' => 'running',
        'user_id' => $sourceServer->user_id,
    ]);
    $targetAllocation->update(['server_id' => $otherServer->id]);

    postJson(
        "/api/daemon/servers/{$sourceServer->id}/runtime",
        [
            'uuid' => '550e8400-e29b-41d4-a716-446655440000',
            'version' => config('app.version'),
            'protocol_version' => config('app.protocol_version'),
            'transfer_id' => $transfer->id,
            'transfer_status' => 'completed',
            'transfer_progress' => 100,
        ],
        ['Authorization' => 'Bearer daemon-secret'],
    )->assertSuccessful();

    $transfer->refresh();
    $sourceServer->refresh();
    $targetAllocation->refresh();

    expect($transfer->status)->toBe('failed');
    expect($transfer->error)->toBe('Target allocation is already assigned to another server.');
    expect($sourceServer->node_id)->toBe($transfer->source_node_id);
    expect($sourceServer->allocation_id)->toBe($sourceAllocation->id);
    expect($sourceServer->status)->toBe('offline');
    expect($targetAllocation->server_id)->toBe($otherServer->id);

    Http::assertNothingSent();
});

test('valid active transfer completes atomically and notifies target and source daemons', function () {
    Http::fake();

    $sourceServer = daemonRuntimeServer();
    $sourceNodeFqdn = $sourceServer->node->fqdn;
    $sourceServer->node->credential->update(['daemon_callback_token' => 'source-callback-token']);
    $sourceAllocation = Allocation::query()->findOrFail($sourceServer->allocation_id);
    $sourceAllocation->update(['server_id' => $sourceServer->id]);
    $sourceServer->update(['status' => 'transferring']);

    $targetNode = Node::factory()->create([
        'daemon_uuid' => '550e8400-e29b-41d4-a716-446655440013',
        'fqdn' => 'target-node.example.test',
        'location_id' => $sourceServer->node->location_id,
    ]);
    NodeCredential::factory()->create([
        'daemon_callback_token' => 'target-callback-token',
        'node_id' => $targetNode->id,
    ]);
    $targetAllocation = Allocation::factory()->create([
        'node_id' => $targetNode->id,
        'server_id' => null,
    ]);

    $transfer = ServerTransfer::factory()->create([
        'server_id' => $sourceServer->id,
        'source_node_id' => $sourceServer->node_id,
        'target_node_id' => $targetNode->id,
        'target_allocation_id' => $targetAllocation->id,
        'status' => 'completing',
    ]);

    postJson(
        "/api/daemon/servers/{$sourceServer->id}/runtime",
        [
            'uuid' => '550e8400-e29b-41d4-a716-446655440000',
            'version' => config('app.version'),
            'protocol_version' => config('app.protocol_version'),
            'transfer_id' => $transfer->id,
            'transfer_status' => 'completed',
            'transfer_progress' => 50,
            'transfer_error' => 'stale warning',
        ],
        ['Authorization' => 'Bearer daemon-secret'],
    )
        ->assertSuccessful()
        ->assertJsonPath('server.status', 'offline');

    $transfer->refresh();
    $sourceServer->refresh();
    $targetAllocation->refresh();
    $sourceAllocation->refresh();

    expect($transfer->status)->toBe('completed');
    expect($transfer->progress)->toBe(100);
    expect($transfer->error)->toBeNull();
    expect($sourceServer->node_id)->toBe($targetNode->id);
    expect($sourceServer->allocation_id)->toBe($targetAllocation->id);
    expect($sourceServer->status)->toBe('offline');
    expect($targetAllocation->server_id)->toBe($sourceServer->id);
    expect($sourceAllocation->server_id)->toBeNull();

    Http::assertSent(fn (Request $request) => str_contains($request->url(), "{$targetNode->fqdn}:") && str_contains($request->url(), '/api/daemon/servers/sync'));
    Http::assertSent(fn (Request $request) => $request->method() === 'DELETE' && str_contains($request->url(), "{$sourceNodeFqdn}:") && str_contains($request->url(), "/api/daemon/servers/{$sourceServer->id}"));
});

test('cancelling an already completed transfer is a no-op', function () {
    Http::fake();

    $sourceServer = daemonRuntimeServer();
    $sourceServer->update(['status' => 'running']);

    $targetNode = Node::factory()->create([
        'location_id' => $sourceServer->node->location_id,
    ]);
    $targetAllocation = Allocation::factory()->create([
        'node_id' => $targetNode->id,
    ]);

    $transfer = ServerTransfer::factory()->create([
        'server_id' => $sourceServer->id,
        'source_node_id' => $sourceServer->node_id,
        'target_node_id' => $targetNode->id,
        'target_allocation_id' => $targetAllocation->id,
        'status' => 'completed',
        'progress' => 100,
    ]);

    $cancelled = app(ServerTransferService::class)->cancel($transfer);

    expect($cancelled)->toBeFalse();
    expect($transfer->fresh()->status)->toBe('completed');
    expect($sourceServer->fresh()->status)->toBe('running');

    Http::assertNothingSent();
});

test('active transfer fails and refreshes model when target allocation does not belong to target node', function () {
    Http::fake();

    $sourceServer = daemonRuntimeServer();
    $sourceServer->update(['status' => 'transferring']);

    $targetNode = Node::factory()->create([
        'location_id' => $sourceServer->node->location_id,
    ]);
    $otherNode = Node::factory()->create([
        'location_id' => $sourceServer->node->location_id,
    ]);
    $mismatchedAllocation = Allocation::factory()->create([
        'node_id' => $otherNode->id,
        'server_id' => null,
    ]);

    $transfer = ServerTransfer::factory()->create([
        'server_id' => $sourceServer->id,
        'source_node_id' => $sourceServer->node_id,
        'target_node_id' => $targetNode->id,
        'target_allocation_id' => $mismatchedAllocation->id,
        'status' => 'completing',
    ]);

    app(ServerTransferService::class)->handleProgress($transfer, [
        'transfer_status' => 'completed',
    ]);

    expect($transfer->status)->toBe('failed');
    expect($transfer->error)->toBe('Target allocation does not belong to the target node.');
    expect($sourceServer->fresh()->status)->toBe('offline');
    expect($sourceServer->fresh()->node_id)->toBe($transfer->source_node_id);

    Http::assertNothingSent();
});

test('active transfer fails and refreshes model when server is no longer on the source node', function () {
    Http::fake();

    $sourceServer = daemonRuntimeServer();
    $sourceServer->update(['status' => 'transferring']);

    $oldSourceNode = Node::factory()->create([
        'location_id' => $sourceServer->node->location_id,
    ]);
    $targetNode = Node::factory()->create([
        'location_id' => $sourceServer->node->location_id,
    ]);
    $targetAllocation = Allocation::factory()->create([
        'node_id' => $targetNode->id,
        'server_id' => null,
    ]);

    $transfer = ServerTransfer::factory()->create([
        'server_id' => $sourceServer->id,
        'source_node_id' => $oldSourceNode->id,
        'target_node_id' => $targetNode->id,
        'target_allocation_id' => $targetAllocation->id,
        'status' => 'completing',
    ]);

    app(ServerTransferService::class)->handleProgress($transfer, [
        'transfer_status' => 'completed',
    ]);

    expect($transfer->status)->toBe('failed');
    expect($transfer->error)->toBe('Server is no longer on the source node.');
    expect($sourceServer->fresh()->status)->toBe('offline');
    expect($targetAllocation->fresh()->server_id)->toBeNull();

    Http::assertNothingSent();
});

test('admin cancel transfer flashes warning when transfer is no longer active during cancellation', function () {
    $admin = User::factory()->create(['is_admin' => true]);
    $sourceServer = daemonRuntimeServer();
    $sourceServer->update(['status' => 'transferring']);

    $targetNode = Node::factory()->create([
        'location_id' => $sourceServer->node->location_id,
    ]);
    $targetAllocation = Allocation::factory()->create([
        'node_id' => $targetNode->id,
    ]);

    $transfer = ServerTransfer::factory()->create([
        'server_id' => $sourceServer->id,
        'source_node_id' => $sourceServer->node_id,
        'target_node_id' => $targetNode->id,
        'target_allocation_id' => $targetAllocation->id,
        'status' => 'archiving',
    ]);

    mock(ServerTransferService::class)
        ->shouldReceive('cancel')
        ->once()
        ->withArgs(fn (ServerTransfer $arg) => $arg->is($transfer))
        ->andReturnFalse();

    actingAs($admin);

    post("/admin/servers/{$sourceServer->id}/transfer/cancel")
        ->assertRedirect()
        ->assertSessionHas('warning', 'Transfer is no longer active.');
});
