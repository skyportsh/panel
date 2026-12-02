<?php

use App\Models\Allocation;
use App\Models\ApiKey;
use App\Models\Cargo;
use App\Models\Location;
use App\Models\Node;
use App\Models\NodeCredential;
use App\Models\Server;
use App\Models\ServerTransfer;
use App\Models\User;
use App\Services\Api\ApiKeyService;
use Illuminate\Http\Client\Request as HttpClientRequest;
use Illuminate\Support\Facades\Http;

use function Pest\Laravel\actingAs;
use function Pest\Laravel\get;
use function Pest\Laravel\getJson;
use function Pest\Laravel\post;
use function Pest\Laravel\postJson;

function transferControllerFixture(): array
{
    $location = Location::factory()->create();

    $sourceNode = Node::factory()->create([
        'location_id' => $location->id,
        'name' => 'Source EU-1',
        'fqdn' => 'src.example.test',
        'daemon_port' => 2800,
        'daemon_uuid' => '550e8400-e29b-41d4-a716-446655440501',
        'use_ssl' => false,
        'status' => 'online',
        'last_seen_at' => now(),
    ]);
    NodeCredential::factory()->create([
        'node_id' => $sourceNode->id,
        'daemon_secret_hash' => hash('sha256', 'src-secret'),
        'daemon_callback_token' => 'src-callback-token',
    ]);

    $targetNode = Node::factory()->create([
        'location_id' => $location->id,
        'name' => 'Target EU-2',
        'fqdn' => 'dst.example.test',
        'daemon_port' => 2800,
        'daemon_uuid' => '550e8400-e29b-41d4-a716-446655440502',
        'use_ssl' => false,
        'status' => 'online',
        'last_seen_at' => now(),
    ]);
    NodeCredential::factory()->create([
        'node_id' => $targetNode->id,
        'daemon_secret_hash' => hash('sha256', 'dst-secret'),
        'daemon_callback_token' => 'dst-callback-token',
    ]);

    $sourceAllocation = Allocation::factory()->create([
        'node_id' => $sourceNode->id,
        'server_id' => null,
    ]);
    $targetAllocation = Allocation::factory()->create([
        'node_id' => $targetNode->id,
        'server_id' => null,
    ]);

    $cargo = Cargo::factory()->create();
    $owner = User::factory()->create(['is_admin' => false]);
    $admin = User::factory()->create(['is_admin' => true]);

    $server = Server::factory()->create([
        'user_id' => $owner->id,
        'node_id' => $sourceNode->id,
        'allocation_id' => $sourceAllocation->id,
        'cargo_id' => $cargo->id,
        'status' => 'offline',
    ]);
    $sourceAllocation->update(['server_id' => $server->id]);

    return compact(
        'location',
        'sourceNode',
        'targetNode',
        'sourceAllocation',
        'targetAllocation',
        'cargo',
        'owner',
        'admin',
        'server',
    );
}

test('non-admin user gets 403 on admin transfer routes', function () {
    ['owner' => $owner, 'server' => $server, 'targetNode' => $targetNode, 'targetAllocation' => $targetAllocation] = transferControllerFixture();

    $this->withoutVite();
    actingAs($owner);

    post(route('admin.servers.transfer', $server), [
        'target_node_id' => $targetNode->id,
        'target_allocation_id' => $targetAllocation->id,
    ])->assertForbidden();

    get(route('admin.servers.transfer.show', $server))->assertForbidden();

    post(route('admin.servers.transfer.cancel', $server))->assertForbidden();
});

test('admin transfer validation rejects missing or non-existent target node and allocation', function (Closure $buildPayload, array $expectedErrors) {
    Http::fake();
    $fixture = transferControllerFixture();
    actingAs($fixture['admin']);

    $this->from('/admin/servers')
        ->post(route('admin.servers.transfer', $fixture['server']), $buildPayload($fixture))
        ->assertRedirect('/admin/servers')
        ->assertSessionHasErrors($expectedErrors);

    expect(ServerTransfer::query()->count())->toBe(0);
    Http::assertNothingSent();
})->with([
    'missing both fields' => [
        fn (): array => [],
        ['target_node_id', 'target_allocation_id'],
    ],
    'missing target_node_id' => [
        fn (array $fixture): array => ['target_allocation_id' => $fixture['targetAllocation']->id],
        ['target_node_id'],
    ],
    'missing target_allocation_id' => [
        fn (array $fixture): array => ['target_node_id' => $fixture['targetNode']->id],
        ['target_allocation_id'],
    ],
    'non-existent target_node_id' => [
        fn (array $fixture): array => [
            'target_node_id' => 999999,
            'target_allocation_id' => $fixture['targetAllocation']->id,
        ],
        ['target_node_id'],
    ],
    'non-existent target_allocation_id' => [
        fn (array $fixture): array => [
            'target_node_id' => $fixture['targetNode']->id,
            'target_allocation_id' => 999999,
        ],
        ['target_allocation_id'],
    ],
]);

test('admin POST transfer initiates transfer, marks server transferring, and dispatches archive to source daemon', function () {
    Http::fake([
        'http://src.example.test:2800/*' => Http::response(['ok' => true], 200),
    ]);

    ['admin' => $admin, 'server' => $server, 'sourceNode' => $sourceNode, 'targetNode' => $targetNode, 'targetAllocation' => $targetAllocation] = transferControllerFixture();

    actingAs($admin)
        ->from('/admin/servers')
        ->post(route('admin.servers.transfer', $server), [
            'target_node_id' => $targetNode->id,
            'target_allocation_id' => $targetAllocation->id,
        ])
        ->assertRedirect('/admin/servers')
        ->assertSessionHas('success', 'Server transfer initiated.');

    $transfer = ServerTransfer::query()->where('server_id', $server->id)->first();

    expect($transfer)->not->toBeNull()
        ->and($transfer->status)->toBe('archiving')
        ->and($transfer->source_node_id)->toBe($sourceNode->id)
        ->and($transfer->target_node_id)->toBe($targetNode->id)
        ->and($transfer->target_allocation_id)->toBe($targetAllocation->id)
        ->and($transfer->progress)->toBe(0)
        ->and($server->fresh()->status)->toBe('transferring');

    Http::assertSent(function (HttpClientRequest $request) use ($server, $transfer): bool {
        return $request->url() === "http://src.example.test:2800/api/daemon/servers/{$server->id}/transfer"
            && $request->hasHeader('Authorization', 'Bearer src-callback-token')
            && $request['action'] === 'archive'
            && $request['transfer_id'] === $transfer->id;
    });
    Http::assertNotSent(fn (HttpClientRequest $request): bool => str_contains($request->url(), 'dst.example.test'));
});

test('admin POST transfer flashes warning when source daemon fails to start archive', function () {
    Http::fake([
        'http://src.example.test:2800/*' => Http::response(['message' => 'Insufficient disk space for archive.'], 500),
    ]);

    ['admin' => $admin, 'server' => $server, 'targetNode' => $targetNode, 'targetAllocation' => $targetAllocation] = transferControllerFixture();

    actingAs($admin)
        ->from('/admin/servers')
        ->post(route('admin.servers.transfer', $server), [
            'target_node_id' => $targetNode->id,
            'target_allocation_id' => $targetAllocation->id,
        ])
        ->assertRedirect('/admin/servers')
        ->assertSessionHas('warning', 'Insufficient disk space for archive.');

    $transfer = ServerTransfer::query()->where('server_id', $server->id)->firstOrFail();

    expect($transfer->status)->toBe('failed')
        ->and($transfer->error)->toBe('Insufficient disk space for archive.')
        ->and($server->fresh()->status)->toBe('offline');
});

test('admin POST transfer/cancel cancels active transfer on both daemons, restores server offline, and flashes success', function () {
    Http::fake([
        'http://src.example.test:2800/*' => Http::response(['ok' => true], 200),
        'http://dst.example.test:2800/*' => Http::response(['ok' => true], 200),
    ]);

    ['admin' => $admin, 'server' => $server, 'sourceNode' => $sourceNode, 'targetNode' => $targetNode, 'targetAllocation' => $targetAllocation] = transferControllerFixture();

    $server->update(['status' => 'transferring']);
    $transfer = ServerTransfer::factory()->create([
        'server_id' => $server->id,
        'source_node_id' => $sourceNode->id,
        'target_node_id' => $targetNode->id,
        'target_allocation_id' => $targetAllocation->id,
        'status' => 'transferring',
        'progress' => 45,
    ]);

    actingAs($admin)
        ->from('/admin/servers')
        ->post(route('admin.servers.transfer.cancel', $server))
        ->assertRedirect('/admin/servers')
        ->assertSessionHas('success', 'Transfer cancelled.');

    expect($transfer->fresh()->status)->toBe('cancelled')
        ->and($transfer->fresh()->error)->toBe('Transfer was cancelled by an administrator.')
        ->and($server->fresh()->status)->toBe('offline');

    Http::assertSent(function (HttpClientRequest $request) use ($server, $transfer): bool {
        return $request->url() === "http://src.example.test:2800/api/daemon/servers/{$server->id}/transfer"
            && $request->hasHeader('Authorization', 'Bearer src-callback-token')
            && $request['action'] === 'cancel'
            && $request['transfer_id'] === $transfer->id;
    });

    Http::assertSent(function (HttpClientRequest $request) use ($server, $transfer): bool {
        return $request->url() === "http://dst.example.test:2800/api/daemon/servers/{$server->id}/transfer"
            && $request->hasHeader('Authorization', 'Bearer dst-callback-token')
            && $request['action'] === 'cancel'
            && $request['transfer_id'] === $transfer->id;
    });
});

test('admin POST transfer/cancel flashes warning when no active transfer exists or transfer is already terminal', function (?string $terminalStatus) {
    Http::fake();
    ['admin' => $admin, 'server' => $server, 'sourceNode' => $sourceNode, 'targetNode' => $targetNode, 'targetAllocation' => $targetAllocation] = transferControllerFixture();

    if ($terminalStatus !== null) {
        ServerTransfer::factory()->create([
            'server_id' => $server->id,
            'source_node_id' => $sourceNode->id,
            'target_node_id' => $targetNode->id,
            'target_allocation_id' => $targetAllocation->id,
            'status' => $terminalStatus,
        ]);
    }

    actingAs($admin)
        ->from('/admin/servers')
        ->post(route('admin.servers.transfer.cancel', $server))
        ->assertRedirect('/admin/servers')
        ->assertSessionHas('warning', 'No active transfer found.');

    Http::assertNothingSent();
})->with([
    'no transfer' => [null],
    'completed' => ['completed'],
    'failed' => ['failed'],
    'cancelled' => ['cancelled'],
]);

test('admin GET transfer returns accurate telemetry, errors, and source cleanup state across statuses', function () {
    ['admin' => $admin, 'server' => $server, 'sourceNode' => $sourceNode, 'targetNode' => $targetNode, 'targetAllocation' => $targetAllocation] = transferControllerFixture();

    actingAs($admin);

    getJson(route('admin.servers.transfer.show', $server))
        ->assertOk()
        ->assertExactJson(['transfer' => null]);

    $archiving = ServerTransfer::factory()->create([
        'server_id' => $server->id,
        'source_node_id' => $sourceNode->id,
        'target_node_id' => $targetNode->id,
        'target_allocation_id' => $targetAllocation->id,
        'status' => 'archiving',
        'progress' => 25,
        'bytes_done' => 2500,
        'bytes_total' => 10000,
        'bytes_per_second' => 125000,
        'error' => null,
    ]);

    getJson(route('admin.servers.transfer.show', $server))
        ->assertOk()
        ->assertJsonPath('transfer.id', $archiving->id)
        ->assertJsonPath('transfer.status', 'archiving')
        ->assertJsonPath('transfer.is_active', true)
        ->assertJsonPath('transfer.progress', 25)
        ->assertJsonPath('transfer.bytes_done', 2500)
        ->assertJsonPath('transfer.bytes_total', 10000)
        ->assertJsonPath('transfer.bytes_per_second', 125000)
        ->assertJsonPath('transfer.error', null)
        ->assertJsonPath('transfer.source_cleanup', null)
        ->assertJsonPath('transfer.source_cleanup_error', null)
        ->assertJsonPath('transfer.source_node', 'Source EU-1')
        ->assertJsonPath('transfer.target_node', 'Target EU-2');

    $failed = ServerTransfer::factory()->create([
        'server_id' => $server->id,
        'source_node_id' => $sourceNode->id,
        'target_node_id' => $targetNode->id,
        'target_allocation_id' => $targetAllocation->id,
        'status' => 'failed',
        'progress' => 60,
        'bytes_done' => 6000,
        'bytes_total' => 10000,
        'bytes_per_second' => 0,
        'error' => 'Archive checksum mismatch.',
    ]);

    getJson(route('admin.servers.transfer.show', $server))
        ->assertOk()
        ->assertJsonPath('transfer.id', $failed->id)
        ->assertJsonPath('transfer.status', 'failed')
        ->assertJsonPath('transfer.is_active', false)
        ->assertJsonPath('transfer.bytes_done', 6000)
        ->assertJsonPath('transfer.bytes_total', 10000)
        ->assertJsonPath('transfer.bytes_per_second', 0)
        ->assertJsonPath('transfer.error', 'Archive checksum mismatch.')
        ->assertJsonPath('transfer.source_cleanup', null)
        ->assertJsonPath('transfer.source_cleanup_error', null);

    $cancelled = ServerTransfer::factory()->create([
        'server_id' => $server->id,
        'source_node_id' => $sourceNode->id,
        'target_node_id' => $targetNode->id,
        'target_allocation_id' => $targetAllocation->id,
        'status' => 'cancelled',
        'progress' => 42,
        'bytes_done' => 4200,
        'bytes_total' => 10000,
        'bytes_per_second' => null,
        'error' => 'Transfer was cancelled by an administrator.',
    ]);

    getJson(route('admin.servers.transfer.show', $server))
        ->assertOk()
        ->assertJsonPath('transfer.id', $cancelled->id)
        ->assertJsonPath('transfer.status', 'cancelled')
        ->assertJsonPath('transfer.is_active', false)
        ->assertJsonPath('transfer.bytes_done', 4200)
        ->assertJsonPath('transfer.bytes_total', 10000)
        ->assertJsonPath('transfer.bytes_per_second', null)
        ->assertJsonPath('transfer.error', 'Transfer was cancelled by an administrator.')
        ->assertJsonPath('transfer.source_cleanup', null);

    $completed = ServerTransfer::factory()->create([
        'server_id' => $server->id,
        'source_node_id' => $sourceNode->id,
        'target_node_id' => $targetNode->id,
        'target_allocation_id' => $targetAllocation->id,
        'status' => 'completed',
        'progress' => 100,
        'bytes_done' => 10000,
        'bytes_total' => 10000,
        'bytes_per_second' => null,
        'error' => null,
        'source_cleaned_at' => null,
        'source_cleanup_attempts' => 2,
        'source_cleanup_error' => 'Source daemon unreachable.',
    ]);

    getJson(route('admin.servers.transfer.show', $server))
        ->assertOk()
        ->assertJsonPath('transfer.id', $completed->id)
        ->assertJsonPath('transfer.status', 'completed')
        ->assertJsonPath('transfer.is_active', false)
        ->assertJsonPath('transfer.progress', 100)
        ->assertJsonPath('transfer.bytes_done', 10000)
        ->assertJsonPath('transfer.bytes_total', 10000)
        ->assertJsonPath('transfer.bytes_per_second', null)
        ->assertJsonPath('transfer.error', null)
        ->assertJsonPath('transfer.source_cleanup', 'retrying')
        ->assertJsonPath('transfer.source_cleanup_error', 'Source daemon unreachable.');

    $completed->update([
        'source_cleaned_at' => now(),
        'source_cleanup_outcome' => ServerTransfer::CLEANUP_REMOVED,
        'source_cleanup_error' => null,
    ]);

    getJson(route('admin.servers.transfer.show', $server))
        ->assertOk()
        ->assertJsonPath('transfer.source_cleanup', 'removed')
        ->assertJsonPath('transfer.source_cleanup_error', null);
});

test('application api rejects unauthenticated and invalid tokens with 401 on transfer endpoints', function () {
    ['server' => $server, 'targetNode' => $targetNode, 'targetAllocation' => $targetAllocation] = transferControllerFixture();

    postJson("/api/v1/application/servers/{$server->id}/transfer", [
        'target_node_id' => $targetNode->id,
        'target_allocation_id' => $targetAllocation->id,
    ])
        ->assertUnauthorized()
        ->assertJsonPath('errors.0.code', 'AuthenticationException');

    postJson("/api/v1/application/servers/{$server->id}/transfer/cancel")
        ->assertUnauthorized()
        ->assertJsonPath('errors.0.code', 'AuthenticationException');

    $this->withToken('skp_a_invalidtoken_secret')
        ->postJson("/api/v1/application/servers/{$server->id}/transfer", [
            'target_node_id' => $targetNode->id,
            'target_allocation_id' => $targetAllocation->id,
        ])
        ->assertUnauthorized()
        ->assertJsonPath('errors.0.code', 'AuthenticationException');

    $this->withToken('skp_a_invalidtoken_secret')
        ->postJson("/api/v1/application/servers/{$server->id}/transfer/cancel")
        ->assertUnauthorized()
        ->assertJsonPath('errors.0.code', 'AuthenticationException');
});

test('application api POST transfer returns 202 accepted with expected server_transfer resource structure', function () {
    Http::fake([
        'http://src.example.test:2800/*' => Http::response(['ok' => true], 200),
    ]);

    ['admin' => $admin, 'server' => $server, 'sourceNode' => $sourceNode, 'targetNode' => $targetNode, 'targetAllocation' => $targetAllocation] = transferControllerFixture();

    $apiKey = app(ApiKeyService::class)->create($admin, ApiKey::TYPE_APPLICATION, [
        'name' => 'Transfer Operator',
        'permissions' => ['admin.servers.transfer'],
    ]);

    $response = $this->withToken($apiKey['plainTextToken'])
        ->postJson("/api/v1/application/servers/{$server->id}/transfer", [
            'target_node_id' => $targetNode->id,
            'target_allocation_id' => $targetAllocation->id,
        ])
        ->assertAccepted();

    $transfer = ServerTransfer::query()->where('server_id', $server->id)->firstOrFail();

    $response->assertExactJson([
        'object' => 'server_transfer',
        'attributes' => [
            'id' => $transfer->id,
            'server_id' => $server->id,
            'source_node_id' => $sourceNode->id,
            'target_node_id' => $targetNode->id,
            'target_allocation_id' => $targetAllocation->id,
            'status' => 'archiving',
            'progress' => 0,
        ],
    ]);

    expect($server->fresh()->status)->toBe('transferring');

    Http::assertSent(function (HttpClientRequest $request) use ($server, $transfer): bool {
        return $request->url() === "http://src.example.test:2800/api/daemon/servers/{$server->id}/transfer"
            && $request['action'] === 'archive'
            && $request['transfer_id'] === $transfer->id;
    });
});

test('application api POST transfer returns 422 on precondition failures', function (string $scenario, string $expectedMessage) {
    Http::fake();
    ['admin' => $admin, 'server' => $server, 'sourceNode' => $sourceNode, 'targetNode' => $targetNode, 'targetAllocation' => $targetAllocation, 'cargo' => $cargo, 'owner' => $owner] = transferControllerFixture();

    $apiKey = app(ApiKeyService::class)->create($admin, ApiKey::TYPE_APPLICATION, [
        'name' => 'Transfer Operator',
        'permissions' => ['admin.servers.transfer'],
    ]);

    $payloadTargetNodeId = $targetNode->id;
    $payloadTargetAllocationId = $targetAllocation->id;

    if ($scenario === 'same_node') {
        $payloadTargetNodeId = $sourceNode->id;
    } elseif ($scenario === 'offline_target') {
        $targetNode->forceFill([
            'status' => 'offline',
            'last_seen_at' => now()->subMinutes(10),
        ])->save();
    } elseif ($scenario === 'reserved_allocation') {
        $otherServer = Server::factory()->create([
            'user_id' => $owner->id,
            'node_id' => $sourceNode->id,
            'cargo_id' => $cargo->id,
            'status' => 'transferring',
        ]);
        ServerTransfer::factory()->create([
            'server_id' => $otherServer->id,
            'source_node_id' => $sourceNode->id,
            'target_node_id' => $targetNode->id,
            'target_allocation_id' => $targetAllocation->id,
            'status' => 'extracting',
        ]);
    }

    $this->withToken($apiKey['plainTextToken'])
        ->postJson("/api/v1/application/servers/{$server->id}/transfer", [
            'target_node_id' => $payloadTargetNodeId,
            'target_allocation_id' => $payloadTargetAllocationId,
        ])
        ->assertUnprocessable()
        ->assertJsonPath('message', $expectedMessage);

    expect(ServerTransfer::query()->where('server_id', $server->id)->exists())->toBeFalse()
        ->and($server->fresh()->status)->toBe('offline');

    Http::assertNothingSent();
})->with([
    'same node' => ['same_node', 'The target node must be different from the current node.'],
    'offline target' => ['offline_target', 'The target node is not online.'],
    'reserved allocation' => ['reserved_allocation', 'The selected allocation is reserved for an in-progress server transfer.'],
]);

test('application api POST transfer/cancel cancels active transfer and returns 422 NoActiveTransfer when none is active', function () {
    Http::fake([
        'http://src.example.test:2800/*' => Http::response(['ok' => true], 200),
        'http://dst.example.test:2800/*' => Http::response(['ok' => true], 200),
    ]);

    ['admin' => $admin, 'server' => $server, 'sourceNode' => $sourceNode, 'targetNode' => $targetNode, 'targetAllocation' => $targetAllocation] = transferControllerFixture();

    $apiKey = app(ApiKeyService::class)->create($admin, ApiKey::TYPE_APPLICATION, [
        'name' => 'Transfer Operator',
        'permissions' => ['admin.servers.transfer'],
    ]);
    $token = $apiKey['plainTextToken'];

    $this->withToken($token)
        ->postJson("/api/v1/application/servers/{$server->id}/transfer/cancel")
        ->assertUnprocessable()
        ->assertJsonPath('errors.0.code', 'NoActiveTransfer')
        ->assertJsonPath('errors.0.detail', 'No active transfer found.');

    $completedTransfer = ServerTransfer::factory()->create([
        'server_id' => $server->id,
        'source_node_id' => $sourceNode->id,
        'target_node_id' => $targetNode->id,
        'target_allocation_id' => $targetAllocation->id,
        'status' => 'completed',
    ]);

    $this->withToken($token)
        ->postJson("/api/v1/application/servers/{$server->id}/transfer/cancel")
        ->assertUnprocessable()
        ->assertJsonPath('errors.0.code', 'NoActiveTransfer')
        ->assertJsonPath('errors.0.detail', 'No active transfer found.');

    $completedTransfer->delete();
    $server->update(['status' => 'transferring']);

    $activeTransfer = ServerTransfer::factory()->create([
        'server_id' => $server->id,
        'source_node_id' => $sourceNode->id,
        'target_node_id' => $targetNode->id,
        'target_allocation_id' => $targetAllocation->id,
        'status' => 'archiving',
    ]);

    $this->withToken($token)
        ->postJson("/api/v1/application/servers/{$server->id}/transfer/cancel")
        ->assertOk()
        ->assertExactJson([
            'object' => 'server_transfer',
            'attributes' => [
                'id' => $activeTransfer->id,
                'status' => 'cancelled',
            ],
        ]);

    expect($activeTransfer->fresh()->status)->toBe('cancelled')
        ->and($server->fresh()->status)->toBe('offline');

    Http::assertSentCount(2);
});

test('Allocation::unavailabilityReason checks node ownership, server assignment, active transfer reservation, and exceptions', function () {
    ['server' => $server, 'sourceNode' => $sourceNode, 'targetNode' => $targetNode, 'sourceAllocation' => $sourceAllocation, 'targetAllocation' => $targetAllocation, 'cargo' => $cargo, 'owner' => $owner] = transferControllerFixture();

    // Belongs to different node.
    expect($sourceAllocation->unavailabilityReason($targetNode->id))
        ->toBe('The selected allocation does not belong to the selected node.');

    // Assigned via allocations.server_id to another server.
    $otherServer = Server::factory()->create([
        'user_id' => $owner->id,
        'node_id' => $targetNode->id,
        'allocation_id' => null,
        'cargo_id' => $cargo->id,
    ]);
    $assignedByColumn = Allocation::factory()->create([
        'node_id' => $targetNode->id,
        'server_id' => $otherServer->id,
    ]);
    expect($assignedByColumn->unavailabilityReason($targetNode->id))
        ->toBe('The selected allocation is already assigned to another server.')
        ->and($assignedByColumn->unavailabilityReason($targetNode->id, $otherServer->id))
        ->toBeNull();

    // Assigned via servers.allocation_id even when allocations.server_id is null.
    $primaryOnlyAlloc = Allocation::factory()->create([
        'node_id' => $targetNode->id,
        'server_id' => null,
    ]);
    $otherServer->update(['allocation_id' => $primaryOnlyAlloc->id]);
    expect($primaryOnlyAlloc->unavailabilityReason($targetNode->id))
        ->toBe('The selected allocation is already assigned to another server.')
        ->and($primaryOnlyAlloc->unavailabilityReason($targetNode->id, $otherServer->id))
        ->toBeNull();

    // Reserved by an active transfer for another server, but allowed for that server itself.
    $activeTransfer = ServerTransfer::factory()->create([
        'server_id' => $server->id,
        'source_node_id' => $sourceNode->id,
        'target_node_id' => $targetNode->id,
        'target_allocation_id' => $targetAllocation->id,
        'status' => 'completing',
    ]);
    expect($targetAllocation->unavailabilityReason($targetNode->id))
        ->toBe('The selected allocation is reserved for an in-progress server transfer.')
        ->and($targetAllocation->unavailabilityReason($targetNode->id, $otherServer->id))
        ->toBe('The selected allocation is reserved for an in-progress server transfer.')
        ->and($targetAllocation->unavailabilityReason($targetNode->id, $server->id))
        ->toBeNull();

    // Terminal transfer no longer reserves the allocation.
    $activeTransfer->update(['status' => 'cancelled']);
    expect($targetAllocation->unavailabilityReason($targetNode->id))->toBeNull();
});

test('Allocation::scopeWithoutActiveTransferReservation filters active reservations and respects exceptServerId', function () {
    ['server' => $serverA, 'sourceNode' => $sourceNode, 'targetNode' => $targetNode, 'targetAllocation' => $freeAlloc, 'cargo' => $cargo, 'owner' => $owner] = transferControllerFixture();

    $serverB = Server::factory()->create([
        'user_id' => $owner->id,
        'node_id' => $sourceNode->id,
        'cargo_id' => $cargo->id,
    ]);

    $reservedByA = Allocation::factory()->create(['node_id' => $targetNode->id, 'server_id' => null]);
    $reservedByB = Allocation::factory()->create(['node_id' => $targetNode->id, 'server_id' => null]);
    $terminalAlloc = Allocation::factory()->create(['node_id' => $targetNode->id, 'server_id' => null]);

    ServerTransfer::factory()->create([
        'server_id' => $serverA->id,
        'source_node_id' => $sourceNode->id,
        'target_node_id' => $targetNode->id,
        'target_allocation_id' => $reservedByA->id,
        'status' => 'transferring',
    ]);
    ServerTransfer::factory()->create([
        'server_id' => $serverB->id,
        'source_node_id' => $sourceNode->id,
        'target_node_id' => $targetNode->id,
        'target_allocation_id' => $reservedByB->id,
        'status' => 'extracting',
    ]);
    ServerTransfer::factory()->create([
        'server_id' => $serverA->id,
        'source_node_id' => $sourceNode->id,
        'target_node_id' => $targetNode->id,
        'target_allocation_id' => $terminalAlloc->id,
        'status' => 'failed',
    ]);

    $availableIds = Allocation::query()
        ->where('node_id', $targetNode->id)
        ->withoutActiveTransferReservation()
        ->pluck('id')
        ->all();

    expect($availableIds)->toEqualCanonicalizing([$freeAlloc->id, $terminalAlloc->id]);

    $availableExceptB = Allocation::query()
        ->where('node_id', $targetNode->id)
        ->withoutActiveTransferReservation($serverB->id)
        ->pluck('id')
        ->all();

    expect($availableExceptB)->toEqualCanonicalizing([$freeAlloc->id, $terminalAlloc->id, $reservedByB->id]);
});

test('ServerTransfer::phaseRank and isActive classify active pipeline stages and terminal statuses', function (?string $status, ?int $expectedRank, bool $expectedActive) {
    expect(ServerTransfer::phaseRank($status))->toBe($expectedRank);

    if ($status !== null) {
        $transfer = new ServerTransfer(['status' => $status]);
        expect($transfer->isActive())->toBe($expectedActive);
    }
})->with([
    'archiving' => ['archiving', 0, true],
    'transferring' => ['transferring', 1, true],
    'extracting' => ['extracting', 2, true],
    'completing' => ['completing', 3, true],
    'completed' => ['completed', null, false],
    'failed' => ['failed', null, false],
    'cancelled' => ['cancelled', null, false],
    'unknown' => ['unknown', null, false],
    'null' => [null, null, false],
]);

test('ServerTransfer::sourceCleanupState reflects pending, retrying, removed, kept, and non-completed states', function () {
    foreach (['archiving', 'transferring', 'extracting', 'completing', 'failed', 'cancelled'] as $nonCompleted) {
        $transfer = new ServerTransfer([
            'status' => $nonCompleted,
            'source_cleaned_at' => now(),
            'source_cleanup_attempts' => 2,
            'source_cleanup_outcome' => ServerTransfer::CLEANUP_REMOVED,
        ]);

        expect($transfer->sourceCleanupState())->toBeNull();
    }

    expect((new ServerTransfer([
        'status' => 'completed',
        'source_cleaned_at' => null,
        'source_cleanup_attempts' => 0,
    ]))->sourceCleanupState())->toBe('pending');

    expect((new ServerTransfer([
        'status' => 'completed',
        'source_cleaned_at' => null,
        'source_cleanup_attempts' => 3,
    ]))->sourceCleanupState())->toBe('retrying');

    expect((new ServerTransfer([
        'status' => 'completed',
        'source_cleaned_at' => now(),
        'source_cleanup_outcome' => null,
    ]))->sourceCleanupState())->toBe(ServerTransfer::CLEANUP_REMOVED);

    expect((new ServerTransfer([
        'status' => 'completed',
        'source_cleaned_at' => now(),
        'source_cleanup_outcome' => ServerTransfer::CLEANUP_REMOVED,
    ]))->sourceCleanupState())->toBe('removed');

    expect((new ServerTransfer([
        'status' => 'completed',
        'source_cleaned_at' => now(),
        'source_cleanup_outcome' => ServerTransfer::CLEANUP_KEPT,
    ]))->sourceCleanupState())->toBe('kept');
});
