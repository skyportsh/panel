<?php

use App\Http\Requests\Daemon\UpdateServerRuntimeRequest;
use App\Jobs\CleanupTransferSource;
use App\Models\Allocation;
use App\Models\Cargo;
use App\Models\Location;
use App\Models\Node;
use App\Models\NodeCredential;
use App\Models\Server;
use App\Models\ServerTransfer;
use App\Models\User;
use App\Services\NodeHeartbeatService;
use App\Services\PanelVersionService;
use App\Services\ServerRuntimeUpdateService;
use App\Services\ServerTransferService;
use Illuminate\Http\Client\ConnectionException;
use Illuminate\Http\Client\Request;
use Illuminate\Support\Facades\Http;
use Illuminate\Support\Facades\Queue;
use Illuminate\Support\Facades\Validator;
use Symfony\Component\HttpKernel\Exception\HttpException;

function createTransferTestFixture(): array
{
    $location = Location::factory()->create();

    $sourceNode = Node::factory()->create([
        'location_id' => $location->id,
        'fqdn' => 'source-node.example.test',
        'daemon_port' => 2800,
        'daemon_uuid' => '550e8400-e29b-41d4-a716-446655440101',
        'use_ssl' => false,
        'status' => 'online',
        'last_seen_at' => now(),
    ]);
    NodeCredential::factory()->create([
        'node_id' => $sourceNode->id,
        'daemon_secret_hash' => hash('sha256', 'source-secret'),
        'daemon_callback_token' => 'source-callback-token-secret',
    ]);

    $targetNode = Node::factory()->create([
        'location_id' => $location->id,
        'fqdn' => 'target-node.example.test',
        'daemon_port' => 2800,
        'daemon_uuid' => '550e8400-e29b-41d4-a716-446655440102',
        'use_ssl' => false,
        'status' => 'online',
        'last_seen_at' => now(),
    ]);
    NodeCredential::factory()->create([
        'node_id' => $targetNode->id,
        'daemon_secret_hash' => hash('sha256', 'target-secret'),
        'daemon_callback_token' => 'target-callback-token-secret',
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
    $user = User::factory()->create();

    $server = Server::factory()->create([
        'node_id' => $sourceNode->id,
        'allocation_id' => $sourceAllocation->id,
        'cargo_id' => $cargo->id,
        'user_id' => $user->id,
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
        'user',
        'server',
    );
}

test('initiate enforces status, target node, credential, and allocation preconditions', function () {
    Http::fake();
    $fixture = createTransferTestFixture();
    $transferService = app(ServerTransferService::class);

    // 1. Installing server is rejected.
    $fixture['server']->update(['status' => 'installing']);
    expect(fn () => $transferService->initiate($fixture['server'], $fixture['targetNode']->id, $fixture['targetAllocation']->id))
        ->toThrow(HttpException::class, 'installing');

    // 2. Transferring server is rejected.
    $fixture['server']->update(['status' => 'transferring']);
    expect(fn () => $transferService->initiate($fixture['server'], $fixture['targetNode']->id, $fixture['targetAllocation']->id))
        ->toThrow(HttpException::class, 'already being transferred');

    // 3. Server with active transfer record is rejected even if server status was drifted.
    $fixture['server']->update(['status' => 'offline']);
    $otherAllocation = Allocation::factory()->create(['node_id' => $fixture['targetNode']->id, 'server_id' => null]);
    $activeTransfer = ServerTransfer::factory()->create([
        'server_id' => $fixture['server']->id,
        'source_node_id' => $fixture['sourceNode']->id,
        'target_node_id' => $fixture['targetNode']->id,
        'target_allocation_id' => $otherAllocation->id,
        'status' => 'archiving',
    ]);
    expect(fn () => $transferService->initiate($fixture['server'], $fixture['targetNode']->id, $fixture['targetAllocation']->id))
        ->toThrow(HttpException::class, 'active transfer');
    $activeTransfer->update(['status' => 'failed']);

    // 4. Same node is rejected.
    expect(fn () => $transferService->initiate($fixture['server'], $fixture['sourceNode']->id, $fixture['targetAllocation']->id))
        ->toThrow(HttpException::class, 'different');

    // 5. Offline target node is rejected.
    $fixture['targetNode']->forceFill(['last_seen_at' => now()->subMinutes(5)])->save();
    expect(fn () => $transferService->initiate($fixture['server'], $fixture['targetNode']->id, $fixture['targetAllocation']->id))
        ->toThrow(HttpException::class, 'not online');
    $fixture['targetNode']->forceFill(['last_seen_at' => now()])->save();

    // 6. Missing target daemon_callback_token is rejected.
    $fixture['targetNode']->credential->update(['daemon_callback_token' => null]);
    expect(fn () => $transferService->initiate($fixture['server']->fresh(), $fixture['targetNode']->id, $fixture['targetAllocation']->id))
        ->toThrow(HttpException::class, 'not configured');
    $fixture['targetNode']->credential->update(['daemon_callback_token' => 'target-callback-token-secret']);

    // 7. Allocation on wrong node is rejected.
    $wrongNodeAllocation = Allocation::factory()->create(['node_id' => $fixture['sourceNode']->id, 'server_id' => null]);
    expect(fn () => $transferService->initiate($fixture['server'], $fixture['targetNode']->id, $wrongNodeAllocation->id))
        ->toThrow(HttpException::class, 'does not belong');

    // 8. Allocation already assigned is rejected.
    $otherServer = Server::factory()->create([
        'node_id' => $fixture['targetNode']->id,
        'allocation_id' => $fixture['targetAllocation']->id,
        'cargo_id' => $fixture['cargo']->id,
        'user_id' => $fixture['user']->id,
    ]);
    $fixture['targetAllocation']->update(['server_id' => $otherServer->id]);
    expect(fn () => $transferService->initiate($fixture['server'], $fixture['targetNode']->id, $fixture['targetAllocation']->id))
        ->toThrow(HttpException::class, 'already assigned');
    $fixture['targetAllocation']->update(['server_id' => null]);
    $otherServer->delete();

    // 9. Allocation reserved by another active transfer is rejected.
    $thirdServer = Server::factory()->create([
        'node_id' => $fixture['sourceNode']->id,
        'allocation_id' => Allocation::factory()->create(['node_id' => $fixture['sourceNode']->id])->id,
        'cargo_id' => $fixture['cargo']->id,
        'user_id' => $fixture['user']->id,
    ]);
    ServerTransfer::factory()->create([
        'server_id' => $thirdServer->id,
        'source_node_id' => $fixture['sourceNode']->id,
        'target_node_id' => $fixture['targetNode']->id,
        'target_allocation_id' => $fixture['targetAllocation']->id,
        'status' => 'transferring',
    ]);
    expect(fn () => $transferService->initiate($fixture['server'], $fixture['targetNode']->id, $fixture['targetAllocation']->id))
        ->toThrow(HttpException::class, 'reserved');

    Http::assertNothingSent();
});

test('orchestration sends prepare with one-time token to target and push without target secret to source', function () {
    Http::fake([
        'http://source-node.example.test:2800/api/daemon/servers/*/transfer' => Http::response(['ok' => true], 200),
        'http://target-node.example.test:2800/api/daemon/servers/*/transfer' => Http::response(['ok' => true], 200),
    ]);

    $fixture = createTransferTestFixture();
    $transferService = app(ServerTransferService::class);
    $transfer = $transferService->initiate($fixture['server'], $fixture['targetNode']->id, $fixture['targetAllocation']->id);

    expect($transfer->status)->toBe('archiving');
    expect($fixture['server']->fresh()->status)->toBe('transferring');
    expect(PanelVersionService::PROTOCOL_VERSION)->toBe(3);

    $sha256 = str_repeat('a1', 32);
    $runtimePayload = [
        'uuid' => $fixture['sourceNode']->daemon_uuid,
        'version' => config('app.version'),
        'protocol_version' => config('app.protocol_version'),
        'transfer_id' => $transfer->id,
        'transfer_status' => 'transferring',
        'transfer_progress' => 50,
        'transfer_archive_size' => 123456,
        'transfer_archive_sha256' => $sha256,
    ];

    expect(Validator::make($runtimePayload, (new UpdateServerRuntimeRequest)->rules())->passes())->toBeTrue();
    expect(Validator::make(
        ['transfer_archive_sha256' => 'not-a-sha256'] + $runtimePayload,
        (new UpdateServerRuntimeRequest)->rules(),
    )->fails())->toBeTrue();

    app(ServerRuntimeUpdateService::class)->record('source-secret', $fixture['server'], $runtimePayload);

    $transfer->refresh();
    expect($transfer->status)->toBe('transferring');
    expect($transfer->archive_size_bytes)->toBe(123456);
    expect($transfer->archive_sha256)->toBe($sha256);
    expect($transfer->target_prepared_at)->not->toBeNull();

    $prepareRequest = null;
    $pushRequest = null;

    Http::assertSent(function (Request $request) use (&$prepareRequest, $fixture): bool {
        if (
            str_contains($request->url(), 'target-node.example.test:2800')
            && ($request['action'] ?? null) === 'prepare'
        ) {
            $prepareRequest = $request;

            return $request->hasHeader('Authorization', 'Bearer target-callback-token-secret')
                && ($request['protocol_version'] ?? null) === 3
                && ($request['server']['node_id'] ?? null) === $fixture['targetNode']->id
                && ($request['server']['allocation']['id'] ?? null) === $fixture['targetAllocation']->id
                && ($request['server']['status'] ?? null) === 'offline';
        }

        return false;
    });

    Http::assertSent(function (Request $request) use (&$pushRequest, $fixture, &$prepareRequest): bool {
        if (
            str_contains($request->url(), 'source-node.example.test:2800')
            && ($request['action'] ?? null) === 'push'
        ) {
            $pushRequest = $request;

            return $request->hasHeader('Authorization', 'Bearer source-callback-token-secret')
                && ($request['protocol_version'] ?? null) === 3
                && ($request['target_protocol_version'] ?? null) === 3
                && str_contains((string) ($request['target_url'] ?? ''), "target-node.example.test:2800/api/daemon/servers/{$fixture['server']->id}/transfer/receive")
                && ($request['transfer_token'] ?? null) === ($prepareRequest['transfer_token'] ?? 'mismatch')
                && ! str_contains((string) json_encode($request->data()), 'target-callback-token-secret');
        }

        return false;
    });

    expect($prepareRequest)->not->toBeNull();
    expect($pushRequest)->not->toBeNull();
    expect(strlen((string) $prepareRequest['transfer_token']))->toBeGreaterThanOrEqual(64);
});

test('orchestration aborts, restores server offline, and cancels both daemons when prepare or push fails', function (string $failingStep) {
    if ($failingStep === 'prepare_redirect') {
        Http::fake([
            'http://target-node.example.test:2800/api/daemon/servers/*/transfer' => Http::response(
                '',
                302,
                ['Location' => 'http://169.254.169.254/latest/meta-data/'],
            ),
            'http://source-node.example.test:2800/api/daemon/servers/*/transfer' => Http::response(['ok' => true], 200),
        ]);
    } else {
        Http::fake([
            'http://target-node.example.test:2800/api/daemon/servers/*/transfer' => Http::response(['ok' => true], 200),
            'http://source-node.example.test:2800/api/daemon/servers/*/transfer' => Http::response(['message' => 'Push rejected'], 500),
        ]);
    }

    $fixture = createTransferTestFixture();
    $fixture['server']->update(['status' => 'transferring']);

    $transfer = ServerTransfer::factory()->create([
        'server_id' => $fixture['server']->id,
        'source_node_id' => $fixture['sourceNode']->id,
        'target_node_id' => $fixture['targetNode']->id,
        'target_allocation_id' => $fixture['targetAllocation']->id,
        'status' => 'archiving',
    ]);

    app(ServerTransferService::class)->handleProgress($transfer, [
        'transfer_status' => 'transferring',
        'transfer_progress' => 50,
        'transfer_archive_size' => 100,
        'transfer_archive_sha256' => str_repeat('ab', 32),
    ]);

    expect($transfer->fresh()->status)->toBe('failed');
    expect($fixture['server']->fresh()->status)->toBe('offline');

    Http::assertSent(fn (Request $request) => str_contains($request->url(), 'source-node.example.test:2800') && ($request['action'] ?? null) === 'cancel');
    Http::assertSent(fn (Request $request) => str_contains($request->url(), 'target-node.example.test:2800') && ($request['action'] ?? null) === 'cancel');
    Http::assertNotSent(fn (Request $request) => str_contains($request->url(), '169.254.169.254'));
})->with(['prepare_redirect', 'push_error']);

test('cancel notifies both source and target daemons and restores server offline', function () {
    Http::fake();
    $fixture = createTransferTestFixture();
    $fixture['server']->update(['status' => 'transferring']);

    $transfer = ServerTransfer::factory()->create([
        'server_id' => $fixture['server']->id,
        'source_node_id' => $fixture['sourceNode']->id,
        'target_node_id' => $fixture['targetNode']->id,
        'target_allocation_id' => $fixture['targetAllocation']->id,
        'status' => 'transferring',
    ]);

    $cancelled = app(ServerTransferService::class)->cancel($transfer);

    expect($cancelled)->toBeTrue();
    expect($transfer->fresh()->status)->toBe('cancelled');
    expect($fixture['server']->fresh()->status)->toBe('offline');

    Http::assertSent(fn (Request $request) => str_contains($request->url(), 'source-node.example.test:2800') && ($request['action'] ?? null) === 'cancel');
    Http::assertSent(fn (Request $request) => str_contains($request->url(), 'target-node.example.test:2800') && ($request['action'] ?? null) === 'cancel');
});

test('finalizeTransfer failure after prepare cleans up prepared target daemon while preserving source server', function () {
    Http::fake();
    $fixture = createTransferTestFixture();
    $fixture['server']->update(['status' => 'transferring']);

    $transfer = ServerTransfer::factory()->create([
        'server_id' => $fixture['server']->id,
        'source_node_id' => $fixture['sourceNode']->id,
        'target_node_id' => $fixture['targetNode']->id,
        'target_allocation_id' => $fixture['targetAllocation']->id,
        'status' => 'transferring',
        'target_prepared_at' => now(),
    ]);

    // Target allocation gets assigned to another server mid-transfer.
    $otherServer = Server::factory()->create([
        'node_id' => $fixture['targetNode']->id,
        'allocation_id' => $fixture['targetAllocation']->id,
        'cargo_id' => $fixture['cargo']->id,
        'user_id' => $fixture['user']->id,
    ]);
    $fixture['targetAllocation']->update(['server_id' => $otherServer->id]);

    app(ServerTransferService::class)->handleProgress($transfer, [
        'transfer_status' => 'completed',
        'transfer_progress' => 100,
    ]);

    expect($transfer->fresh()->status)->toBe('failed');
    expect($fixture['server']->fresh()->status)->toBe('offline');
    expect($fixture['server']->fresh()->node_id)->toBe($fixture['sourceNode']->id);

    // Target daemon is told to cancel/cleanup; source daemon is NOT deleted.
    Http::assertSent(fn (Request $request) => str_contains($request->url(), 'target-node.example.test:2800') && ($request['action'] ?? null) === 'cancel');
    Http::assertNotSent(fn (Request $request) => $request->method() === 'DELETE');
});

test('initiate marks transfer failed and restores server offline when source daemon fails or redirects', function () {
    Http::fake([
        'http://source-node.example.test:2800/api/daemon/servers/*/transfer' => Http::response(
            '',
            302,
            ['Location' => 'http://169.254.169.254/latest/meta-data/'],
        ),
    ]);

    $fixture = createTransferTestFixture();
    $transfer = app(ServerTransferService::class)->initiate(
        $fixture['server'],
        $fixture['targetNode']->id,
        $fixture['targetAllocation']->id,
    );

    expect($transfer->fresh()->status)->toBe('failed');
    expect($fixture['server']->fresh()->status)->toBe('offline');
    Http::assertNotSent(fn (Request $request) => str_contains($request->url(), '169.254.169.254'));
});

test('orchestration aborts and cancels source daemon if target node goes offline before push', function () {
    Http::fake();

    $fixture = createTransferTestFixture();
    $fixture['server']->update(['status' => 'transferring']);
    $fixture['targetNode']->forceFill(['last_seen_at' => now()->subMinutes(10)])->save();

    $transfer = ServerTransfer::factory()->create([
        'server_id' => $fixture['server']->id,
        'source_node_id' => $fixture['sourceNode']->id,
        'target_node_id' => $fixture['targetNode']->id,
        'target_allocation_id' => $fixture['targetAllocation']->id,
        'status' => 'archiving',
    ]);

    app(ServerTransferService::class)->handleProgress($transfer, [
        'transfer_status' => 'transferring',
        'transfer_progress' => 50,
        'transfer_archive_size' => 100,
        'transfer_archive_sha256' => str_repeat('cd', 32),
    ]);

    expect($transfer->fresh()->status)->toBe('failed');
    expect($transfer->fresh()->error)->toBe('The target node is not online.');
    expect($fixture['server']->fresh()->status)->toBe('offline');

    Http::assertSent(fn (Request $request) => str_contains($request->url(), 'source-node.example.test:2800') && ($request['action'] ?? null) === 'cancel');
    Http::assertNotSent(fn (Request $request) => str_contains($request->url(), 'target-node.example.test:2800'));
});

function transferProgressPayload(ServerTransfer $transfer, Node $node, array $overrides = []): array
{
    return [
        'uuid' => $node->daemon_uuid,
        'version' => config('app.version'),
        'protocol_version' => config('app.protocol_version'),
        'transfer_id' => $transfer->id,
        ...$overrides,
    ];
}

test('progress callbacks persist byte metrics and ignore stale or out-of-order updates', function () {
    Http::fake();
    $fixture = createTransferTestFixture();
    $fixture['server']->update(['status' => 'transferring']);

    $transfer = ServerTransfer::factory()->create([
        'server_id' => $fixture['server']->id,
        'source_node_id' => $fixture['sourceNode']->id,
        'target_node_id' => $fixture['targetNode']->id,
        'target_allocation_id' => $fixture['targetAllocation']->id,
        'status' => 'transferring',
        'progress' => 45,
        'target_prepared_at' => now(),
    ]);

    $runtime = app(ServerRuntimeUpdateService::class);
    $record = fn (array $overrides) => $runtime->record(
        'source-secret',
        $fixture['server'],
        transferProgressPayload($transfer, $fixture['sourceNode'], $overrides),
    );

    $progressPayload = transferProgressPayload($transfer, $fixture['sourceNode'], [
        'transfer_status' => 'transferring',
        'transfer_progress' => 70,
        'transfer_bytes_done' => 500,
        'transfer_bytes_total' => 1000,
        'transfer_bytes_per_second' => 250,
    ]);
    expect(Validator::make($progressPayload, (new UpdateServerRuntimeRequest)->rules())->passes())->toBeTrue();

    $record([
        'transfer_status' => 'transferring',
        'transfer_progress' => 70,
        'transfer_bytes_done' => 500,
        'transfer_bytes_total' => 1000,
        'transfer_bytes_per_second' => 250,
    ]);

    $transfer->refresh();
    expect($transfer->progress)->toBe(70)
        ->and($transfer->bytes_done)->toBe(500)
        ->and($transfer->bytes_total)->toBe(1000)
        ->and($transfer->bytes_per_second)->toBe(250);

    $record(['transfer_status' => 'transferring', 'transfer_progress' => 60, 'transfer_bytes_done' => 300]);
    expect($transfer->fresh()->progress)->toBe(70)
        ->and($transfer->fresh()->bytes_done)->toBe(500);

    $record(['transfer_status' => 'extracting', 'transfer_progress' => 96, 'transfer_bytes_done' => 1000]);
    expect($transfer->fresh()->status)->toBe('extracting')
        ->and($transfer->fresh()->progress)->toBe(96);

    $record(['transfer_status' => 'transferring', 'transfer_progress' => 90]);
    expect($transfer->fresh()->status)->toBe('extracting')
        ->and($transfer->fresh()->progress)->toBe(96);

    $record(['transfer_status' => 'archiving', 'transfer_progress' => 10]);
    expect($transfer->fresh()->status)->toBe('extracting');

    Http::assertNothingSent();
});

test('failed transfer keeps the last reported progress and records the error', function () {
    Http::fake();
    $fixture = createTransferTestFixture();
    $fixture['server']->update(['status' => 'transferring']);

    $transfer = ServerTransfer::factory()->create([
        'server_id' => $fixture['server']->id,
        'source_node_id' => $fixture['sourceNode']->id,
        'target_node_id' => $fixture['targetNode']->id,
        'target_allocation_id' => $fixture['targetAllocation']->id,
        'status' => 'archiving',
        'progress' => 30,
    ]);

    app(ServerRuntimeUpdateService::class)->record(
        'source-secret',
        $fixture['server'],
        transferProgressPayload($transfer, $fixture['sourceNode'], [
            'transfer_status' => 'failed',
            'transfer_progress' => 0,
            'transfer_error' => 'Failed to create transfer archive: disk full',
        ]),
    );

    $transfer->refresh();
    expect($transfer->status)->toBe('failed')
        ->and($transfer->progress)->toBe(30)
        ->and($transfer->error)->toBe('Failed to create transfer archive: disk full')
        ->and($fixture['server']->fresh()->status)->toBe('offline');
});

test('admin can poll the latest transfer progress as json', function () {
    Http::fake();
    $fixture = createTransferTestFixture();

    $this->actingAs(User::factory()->create(['is_admin' => true]))
        ->getJson(route('admin.servers.transfer.show', $fixture['server']))
        ->assertOk()
        ->assertExactJson(['transfer' => null]);

    ServerTransfer::factory()->create([
        'server_id' => $fixture['server']->id,
        'source_node_id' => $fixture['sourceNode']->id,
        'target_node_id' => $fixture['targetNode']->id,
        'target_allocation_id' => $fixture['targetAllocation']->id,
        'status' => 'failed',
        'error' => 'old failure',
    ]);
    $latest = ServerTransfer::factory()->create([
        'server_id' => $fixture['server']->id,
        'source_node_id' => $fixture['sourceNode']->id,
        'target_node_id' => $fixture['targetNode']->id,
        'target_allocation_id' => $fixture['targetAllocation']->id,
        'status' => 'transferring',
        'progress' => 62,
        'bytes_done' => 2048,
        'bytes_total' => 4096,
        'bytes_per_second' => 1024,
    ]);

    $this->actingAs(User::factory()->create(['is_admin' => true]))
        ->getJson(route('admin.servers.transfer.show', $fixture['server']))
        ->assertOk()
        ->assertJsonPath('transfer.id', $latest->id)
        ->assertJsonPath('transfer.status', 'transferring')
        ->assertJsonPath('transfer.is_active', true)
        ->assertJsonPath('transfer.progress', 62)
        ->assertJsonPath('transfer.bytes_done', 2048)
        ->assertJsonPath('transfer.bytes_total', 4096)
        ->assertJsonPath('transfer.bytes_per_second', 1024)
        ->assertJsonPath('transfer.source_cleanup', null)
        ->assertJsonPath('transfer.source_node', $fixture['sourceNode']->name)
        ->assertJsonPath('transfer.target_node', $fixture['targetNode']->name);
});

test('non-admins cannot poll transfer progress', function () {
    $fixture = createTransferTestFixture();

    $this->actingAs(User::factory()->create(['is_admin' => false]))
        ->getJson(route('admin.servers.transfer.show', $fixture['server']))
        ->assertForbidden();
});

test('completed callback finalises byte metrics and clears the transfer rate', function () {
    Http::fake();
    $fixture = createTransferTestFixture();
    $fixture['server']->update(['status' => 'transferring']);

    $transfer = ServerTransfer::factory()->create([
        'server_id' => $fixture['server']->id,
        'source_node_id' => $fixture['sourceNode']->id,
        'target_node_id' => $fixture['targetNode']->id,
        'target_allocation_id' => $fixture['targetAllocation']->id,
        'status' => 'extracting',
        'progress' => 98,
        'bytes_done' => 3000,
        'bytes_total' => 4096,
        'bytes_per_second' => 512,
        'target_prepared_at' => now(),
    ]);

    app(ServerRuntimeUpdateService::class)->record(
        'source-secret',
        $fixture['server'],
        transferProgressPayload($transfer, $fixture['sourceNode'], [
            'transfer_status' => 'completed',
            'transfer_progress' => 100,
            'transfer_archive_size' => 4096,
        ]),
    );

    $transfer->refresh();
    expect($transfer->status)->toBe('completed')
        ->and($transfer->progress)->toBe(100)
        ->and($transfer->bytes_done)->toBe(4096)
        ->and($transfer->bytes_total)->toBe(4096)
        ->and($transfer->bytes_per_second)->toBeNull()
        ->and($fixture['server']->fresh()->node_id)->toBe($fixture['targetNode']->id);
});

function completedTransferFixture(array $transferAttributes = []): array
{
    $fixture = createTransferTestFixture();
    $fixture['server']->update([
        'node_id' => $fixture['targetNode']->id,
        'allocation_id' => $fixture['targetAllocation']->id,
    ]);

    $fixture['transfer'] = ServerTransfer::factory()->create([
        'server_id' => $fixture['server']->id,
        'source_node_id' => $fixture['sourceNode']->id,
        'target_node_id' => $fixture['targetNode']->id,
        'target_allocation_id' => $fixture['targetAllocation']->id,
        'status' => 'completed',
        'progress' => 100,
        ...$transferAttributes,
    ]);

    return $fixture;
}

function recordSourceHeartbeat(Node $node): void
{
    app(NodeHeartbeatService::class)->record('source-secret', [
        'uuid' => $node->daemon_uuid,
        'version' => '1.0.0',
        'protocol_version' => config('app.protocol_version'),
    ]);
}

test('a completed transfer purges the server and its files from the source node', function () {
    Http::fake([
        'http://source-node.example.test:2800/*' => Http::response(['ok' => true, 'volume_purged' => true]),
        '*' => Http::response(['ok' => true]),
    ]);
    $fixture = createTransferTestFixture();
    $fixture['server']->update(['status' => 'transferring']);

    $transfer = ServerTransfer::factory()->create([
        'server_id' => $fixture['server']->id,
        'source_node_id' => $fixture['sourceNode']->id,
        'target_node_id' => $fixture['targetNode']->id,
        'target_allocation_id' => $fixture['targetAllocation']->id,
        'status' => 'extracting',
        'progress' => 98,
        'target_prepared_at' => now(),
    ]);

    app(ServerTransferService::class)->handleProgress($transfer, ['transfer_status' => 'completed']);

    Http::assertSent(fn (Request $request): bool => $request->method() === 'DELETE'
        && $request->url() === "http://source-node.example.test:2800/api/daemon/servers/{$fixture['server']->id}"
        && $request['purge_volume'] === true
        && $request->hasHeader('Authorization', 'Bearer source-callback-token-secret'));
    Http::assertNotSent(fn (Request $request): bool => $request->method() === 'DELETE'
        && str_contains($request->url(), 'target-node.example.test'));

    $transfer->refresh();
    expect($transfer->source_cleaned_at)->not->toBeNull()
        ->and($transfer->source_cleanup_error)->toBeNull()
        ->and($transfer->sourceCleanupState())->toBe(ServerTransfer::CLEANUP_REMOVED);
});

test('source cleanup failures are recorded and retried once the source node heartbeats again', function () {
    Http::fake([
        'http://source-node.example.test:2800/*' => Http::sequence()
            ->push(['message' => 'A transfer is still in progress for this server.'], 409)
            ->push(['ok' => true, 'volume_purged' => true]),
    ]);
    $fixture = completedTransferFixture();
    $transfer = $fixture['transfer'];

    expect(app(ServerTransferService::class)->cleanupSource($transfer))->toBeFalse();
    $transfer->refresh();
    expect($transfer->source_cleaned_at)->toBeNull()
        ->and($transfer->source_cleanup_attempts)->toBe(1)
        ->and($transfer->source_cleanup_error)->toBe('A transfer is still in progress for this server.')
        ->and($transfer->sourceCleanupState())->toBe('retrying');

    recordSourceHeartbeat($fixture['sourceNode']);
    expect($transfer->fresh()->source_cleaned_at)->toBeNull();

    $this->travel(6)->minutes();
    recordSourceHeartbeat($fixture['sourceNode']);

    $transfer->refresh();
    expect($transfer->source_cleaned_at)->not->toBeNull()
        ->and($transfer->source_cleanup_error)->toBeNull()
        ->and($transfer->sourceCleanupState())->toBe(ServerTransfer::CLEANUP_REMOVED);
    Http::assertSentCount(2);
});

test('the heartbeat gives up on cleanups older than thirty days', function () {
    Http::fake();
    $fixture = completedTransferFixture(['source_cleanup_attempts' => 3]);
    $fixture['transfer']->forceFill([
        'created_at' => now()->subDays(31),
        'updated_at' => now()->subDays(31),
    ])->save();

    recordSourceHeartbeat($fixture['sourceNode']);

    Http::assertNothingSent();
    expect($fixture['transfer']->fresh()->source_cleaned_at)->toBeNull();
});

test('source cleanup keeps retrying when the source daemon ignores purge_volume', function () {
    Http::fake(['http://source-node.example.test:2800/*' => Http::response(['ok' => true])]);
    $fixture = completedTransferFixture();

    expect(app(ServerTransferService::class)->cleanupSource($fixture['transfer']))->toBeFalse();

    $transfer = $fixture['transfer']->fresh();
    expect($transfer->source_cleaned_at)->toBeNull()
        ->and($transfer->sourceCleanupState())->toBe('retrying')
        ->and($transfer->source_cleanup_error)->toContain('older skyportd');
});

test('source cleanup records unreachable or unconfigured source nodes', function (string $scenario, string $expectedError) {
    $fixture = completedTransferFixture();

    if ($scenario === 'unreachable') {
        Http::fake(fn () => throw new ConnectionException('Connection refused'));
    } else {
        Http::fake();
        $fixture['sourceNode']->credential->update(['daemon_callback_token' => null]);
    }

    expect(app(ServerTransferService::class)->cleanupSource($fixture['transfer']))->toBeFalse();

    $transfer = $fixture['transfer']->fresh();
    expect($transfer->source_cleanup_error)->toBe($expectedError)
        ->and($transfer->source_cleanup_attempts)->toBe(1);
})->with([
    'unreachable node' => ['unreachable', 'Could not reach the source node.'],
    'missing credentials' => ['unconfigured', 'The source node is not configured for daemon communication.'],
]);

test('source cleanup never purges a node the server runs on again', function () {
    Http::fake();
    $fixture = completedTransferFixture();
    $fixture['server']->update(['node_id' => $fixture['sourceNode']->id]);

    expect(app(ServerTransferService::class)->cleanupSource($fixture['transfer']))->toBeTrue();

    Http::assertNothingSent();
    $transfer = $fixture['transfer']->fresh();
    expect($transfer->source_cleaned_at)->not->toBeNull()
        ->and($transfer->source_cleanup_error)->toBeNull()
        ->and($transfer->sourceCleanupState())->toBe(ServerTransfer::CLEANUP_KEPT);
});

test('source cleanup waits while the server is being transferred back to the source node', function () {
    Http::fake();
    $fixture = completedTransferFixture();
    ServerTransfer::factory()->create([
        'server_id' => $fixture['server']->id,
        'source_node_id' => $fixture['targetNode']->id,
        'target_node_id' => $fixture['sourceNode']->id,
        'target_allocation_id' => $fixture['sourceAllocation']->id,
        'status' => 'transferring',
    ]);

    expect(app(ServerTransferService::class)->cleanupSource($fixture['transfer']))->toBeFalse();

    Http::assertNothingSent();
    expect($fixture['transfer']->fresh()->source_cleaned_at)->toBeNull();
});

test('a transfer back to a node cannot start while the previous copy there is still being removed', function () {
    Http::fake();
    $fixture = completedTransferFixture();
    $fixture['sourceAllocation']->update(['server_id' => null]);

    expect(fn () => app(ServerTransferService::class)->initiate(
        $fixture['server'],
        $fixture['sourceNode']->id,
        $fixture['sourceAllocation']->id,
    ))->toThrow(HttpException::class, 'still being removed');

    $fixture['transfer']->update(['source_cleaned_at' => now(), 'source_cleanup_outcome' => ServerTransfer::CLEANUP_REMOVED]);

    expect(app(ServerTransferService::class)->initiate(
        $fixture['server'],
        $fixture['sourceNode']->id,
        $fixture['sourceAllocation']->id,
    )->status)->toBe('archiving');
});

test('the cleanup job backs off while the source node is unreachable', function () {
    Http::fake(['http://source-node.example.test:2800/*' => Http::response(['message' => 'down'], 503)]);
    $fixture = completedTransferFixture();

    $job = (new CleanupTransferSource($fixture['transfer']->id))->withFakeQueueInteractions();
    $job->handle(app(ServerTransferService::class));

    $job->assertReleased(delay: 15);
});

test('the cleanup job finishes without releasing once the source is clean', function () {
    Http::fake(['http://source-node.example.test:2800/*' => Http::response(['ok' => true, 'volume_purged' => true])]);
    $fixture = completedTransferFixture();

    $job = (new CleanupTransferSource($fixture['transfer']->id))->withFakeQueueInteractions();
    $job->handle(app(ServerTransferService::class));

    $job->assertNotReleased();
    expect($fixture['transfer']->fresh()->sourceCleanupState())->toBe(ServerTransfer::CLEANUP_REMOVED);
});

test('admin transfer status reports the source cleanup state', function (array $attributes, string $expectedState, ?string $expectedError) {
    $fixture = completedTransferFixture($attributes);

    $this->actingAs(User::factory()->create(['is_admin' => true]))
        ->getJson(route('admin.servers.transfer.show', $fixture['server']))
        ->assertOk()
        ->assertJsonPath('transfer.source_cleanup', $expectedState)
        ->assertJsonPath('transfer.source_cleanup_error', $expectedError);
})->with([
    'pending' => [[], 'pending', null],
    'retrying' => [['source_cleanup_attempts' => 2, 'source_cleanup_error' => 'Could not reach the source node.'], 'retrying', 'Could not reach the source node.'],
    'removed' => [['source_cleaned_at' => now(), 'source_cleanup_outcome' => 'removed'], 'removed', null],
    'kept' => [['source_cleaned_at' => now(), 'source_cleanup_outcome' => 'kept'], 'kept', null],
]);

test('initiate cancels source daemon if transfer is cancelled while archive request is in flight', function () {
    $recordedActions = [];

    Http::fake(function (Request $request) use (&$recordedActions) {
        $node = str_contains($request->url(), 'target-node.example.test') ? 'target' : 'source';
        $action = (string) ($request['action'] ?? '');
        $recordedActions[] = "{$node}:{$action}";

        if ($action === 'archive') {
            $inFlightTransfer = ServerTransfer::query()->findOrFail($request['transfer_id']);
            app(ServerTransferService::class)->cancel($inFlightTransfer);
        }

        return Http::response(['ok' => true], 200);
    });

    $fixture = createTransferTestFixture();
    $transfer = app(ServerTransferService::class)->initiate(
        $fixture['server'],
        $fixture['targetNode']->id,
        $fixture['targetAllocation']->id,
    );

    expect($transfer->fresh()->status)->toBe('cancelled')
        ->and($fixture['server']->fresh()->status)->toBe('offline')
        ->and($recordedActions)->toBe([
            'source:archive',
            'source:cancel',
            'target:cancel',
            'source:cancel',
        ]);
});

test('orchestration cancels target and source without calling push when cancelled during prepare', function () {
    $fixture = createTransferTestFixture();
    $fixture['server']->update(['status' => 'transferring']);

    $transfer = ServerTransfer::factory()->create([
        'server_id' => $fixture['server']->id,
        'source_node_id' => $fixture['sourceNode']->id,
        'target_node_id' => $fixture['targetNode']->id,
        'target_allocation_id' => $fixture['targetAllocation']->id,
        'status' => 'archiving',
    ]);

    $recordedActions = [];

    Http::fake(function (Request $request) use (&$recordedActions, $transfer) {
        $node = str_contains($request->url(), 'target-node.example.test') ? 'target' : 'source';
        $action = (string) ($request['action'] ?? '');
        $recordedActions[] = "{$node}:{$action}";

        if ($action === 'prepare') {
            app(ServerTransferService::class)->cancel($transfer->fresh());
        }

        return Http::response(['ok' => true], 200);
    });

    app(ServerTransferService::class)->handleProgress($transfer, [
        'transfer_status' => 'transferring',
        'transfer_progress' => 50,
        'transfer_archive_size' => 100,
        'transfer_archive_sha256' => str_repeat('ef', 32),
    ]);

    expect($transfer->fresh()->status)->toBe('cancelled')
        ->and($fixture['server']->fresh()->status)->toBe('offline')
        ->and($recordedActions)->toBe([
            'target:prepare',
            'source:cancel',
            'target:cancel',
            'target:cancel',
            'source:cancel',
        ]);

    Http::assertNotSent(fn (Request $request) => ($request['action'] ?? null) === 'push');
});

test('orchestration cancels both daemons when cancelled while push request is in flight', function () {
    $fixture = createTransferTestFixture();
    $fixture['server']->update(['status' => 'transferring']);

    $transfer = ServerTransfer::factory()->create([
        'server_id' => $fixture['server']->id,
        'source_node_id' => $fixture['sourceNode']->id,
        'target_node_id' => $fixture['targetNode']->id,
        'target_allocation_id' => $fixture['targetAllocation']->id,
        'status' => 'archiving',
    ]);

    $recordedActions = [];

    Http::fake(function (Request $request) use (&$recordedActions, $transfer) {
        $node = str_contains($request->url(), 'target-node.example.test') ? 'target' : 'source';
        $action = (string) ($request['action'] ?? '');
        $recordedActions[] = "{$node}:{$action}";

        if ($action === 'push') {
            app(ServerTransferService::class)->cancel($transfer->fresh());
        }

        return Http::response(['ok' => true], 200);
    });

    app(ServerTransferService::class)->handleProgress($transfer, [
        'transfer_status' => 'transferring',
        'transfer_progress' => 50,
        'transfer_archive_size' => 100,
        'transfer_archive_sha256' => str_repeat('ab', 32),
    ]);

    expect($transfer->fresh()->status)->toBe('cancelled')
        ->and($fixture['server']->fresh()->status)->toBe('offline')
        ->and($recordedActions)->toBe([
            'target:prepare',
            'source:push',
            'source:cancel',
            'target:cancel',
            'source:cancel',
            'target:cancel',
        ]);
});

test('admin transfer route flashes warning and not success when source daemon fails synchronously', function () {
    Http::fake([
        'http://source-node.example.test:2800/api/daemon/servers/*/transfer' => Http::response(
            ['message' => 'Source daemon refused transfer.'],
            500,
        ),
    ]);

    $fixture = createTransferTestFixture();
    $admin = User::factory()->create(['is_admin' => true]);

    $response = $this->actingAs($admin)
        ->from('/admin/servers')
        ->post(route('admin.servers.transfer', $fixture['server']), [
            'target_node_id' => $fixture['targetNode']->id,
            'target_allocation_id' => $fixture['targetAllocation']->id,
        ]);

    $response->assertRedirect('/admin/servers')
        ->assertSessionHas('warning', 'Source daemon refused transfer.')
        ->assertSessionMissing('success');

    $transfer = ServerTransfer::query()->where('server_id', $fixture['server']->id)->latest('id')->first();
    expect($transfer)->not->toBeNull()
        ->and($transfer->status)->toBe('failed')
        ->and($fixture['server']->fresh()->status)->toBe('offline');
});

function expectInitiateRejectedWith422(Closure $action, string $expectedMessageFragment): void
{
    $caught = null;

    try {
        $action();
    } catch (HttpException $exception) {
        $caught = $exception;
    }

    expect($caught)->toBeInstanceOf(HttpException::class)
        ->and($caught?->getStatusCode())->toBe(422)
        ->and($caught?->getMessage())->toContain($expectedMessageFragment);
}

test('initiate rejects with 422 for wrong-node allocation, isolated allocation assignment, active transfer reservations, and missing target uuid or token', function () {
    Http::fake();
    $fixture = createTransferTestFixture();
    $transferService = app(ServerTransferService::class);

    // 1. Target allocation belongs to a different node.
    $wrongNodeAllocation = Allocation::factory()->create(['node_id' => $fixture['sourceNode']->id, 'server_id' => null]);
    expectInitiateRejectedWith422(
        fn () => $transferService->initiate($fixture['server'], $fixture['targetNode']->id, $wrongNodeAllocation->id),
        'does not belong',
    );

    // 2a. Target allocation assigned only via allocations.server_id (servers.allocation_id points elsewhere).
    $otherPrimaryAllocation = Allocation::factory()->create(['node_id' => $fixture['targetNode']->id, 'server_id' => null]);
    $otherServer = Server::factory()->create([
        'node_id' => $fixture['targetNode']->id,
        'allocation_id' => $otherPrimaryAllocation->id,
        'cargo_id' => $fixture['cargo']->id,
        'user_id' => $fixture['user']->id,
    ]);
    $otherPrimaryAllocation->update(['server_id' => $otherServer->id]);
    $fixture['targetAllocation']->update(['server_id' => $otherServer->id]);

    expectInitiateRejectedWith422(
        fn () => $transferService->initiate($fixture['server'], $fixture['targetNode']->id, $fixture['targetAllocation']->id),
        'already assigned',
    );

    // 2b. Target allocation assigned only via servers.allocation_id (allocations.server_id is null).
    $fixture['targetAllocation']->update(['server_id' => null]);
    $otherServer->update(['allocation_id' => $fixture['targetAllocation']->id]);

    expectInitiateRejectedWith422(
        fn () => $transferService->initiate($fixture['server'], $fixture['targetNode']->id, $fixture['targetAllocation']->id),
        'already assigned',
    );

    $otherServer->update(['allocation_id' => $otherPrimaryAllocation->id]);

    // 3. Target allocation reserved by another server across active transfer statuses.
    foreach (ServerTransfer::ACTIVE_STATUSES as $activeStatus) {
        $reservation = ServerTransfer::factory()->create([
            'server_id' => $otherServer->id,
            'source_node_id' => $fixture['targetNode']->id,
            'target_node_id' => $fixture['targetNode']->id,
            'target_allocation_id' => $fixture['targetAllocation']->id,
            'status' => $activeStatus,
        ]);

        expectInitiateRejectedWith422(
            fn () => $transferService->initiate($fixture['server'], $fixture['targetNode']->id, $fixture['targetAllocation']->id),
            'reserved',
        );

        $reservation->delete();
    }

    // 4a. Target node missing daemon_uuid.
    $originalTargetUuid = $fixture['targetNode']->daemon_uuid;
    $fixture['targetNode']->forceFill(['daemon_uuid' => null])->save();
    expectInitiateRejectedWith422(
        fn () => $transferService->initiate($fixture['server'], $fixture['targetNode']->id, $fixture['targetAllocation']->id),
        'not configured',
    );
    $fixture['targetNode']->forceFill(['daemon_uuid' => $originalTargetUuid])->save();

    // 4b. Target node missing daemon_callback_token and missing credential record.
    $fixture['targetNode']->credential->update(['daemon_callback_token' => null]);
    expectInitiateRejectedWith422(
        fn () => $transferService->initiate($fixture['server'], $fixture['targetNode']->id, $fixture['targetAllocation']->id),
        'not configured',
    );
    $fixture['targetNode']->credential->delete();
    expectInitiateRejectedWith422(
        fn () => $transferService->initiate($fixture['server'], $fixture['targetNode']->id, $fixture['targetAllocation']->id),
        'not configured',
    );

    expect(ServerTransfer::query()->where('server_id', $fixture['server']->id)->exists())->toBeFalse()
        ->and($fixture['server']->fresh()->status)->toBe('offline');
    Http::assertNothingSent();
});

test('initiate marks transfer failed, restores server offline, and records error when source lacks callback token or archive throws ConnectionException', function (string $scenario) {
    if ($scenario === 'connection_exception') {
        Http::fake(fn () => throw new ConnectionException('Connection timed out'));
    } else {
        Http::fake();
    }

    $fixture = createTransferTestFixture();

    if ($scenario === 'missing_callback_token') {
        $fixture['sourceNode']->credential->update(['daemon_callback_token' => null]);
    }

    $transfer = app(ServerTransferService::class)->initiate(
        $fixture['server'],
        $fixture['targetNode']->id,
        $fixture['targetAllocation']->id,
    );

    $transfer->refresh();
    expect($transfer->status)->toBe('failed')
        ->and($transfer->error)->toBe('Could not reach the source daemon.')
        ->and($fixture['server']->fresh()->status)->toBe('offline');

    if ($scenario === 'missing_callback_token') {
        Http::assertNothingSent();
    }
})->with(['missing_callback_token', 'connection_exception']);

test('initiateTransferToTarget marks transfer failed, restores server offline, and cancels source when archive_sha256 is missing or invalid', function (?string $sha256) {
    Http::fake();
    $fixture = createTransferTestFixture();
    $fixture['server']->update(['status' => 'transferring']);

    $transfer = ServerTransfer::factory()->create([
        'server_id' => $fixture['server']->id,
        'source_node_id' => $fixture['sourceNode']->id,
        'target_node_id' => $fixture['targetNode']->id,
        'target_allocation_id' => $fixture['targetAllocation']->id,
        'status' => 'archiving',
    ]);

    $payload = [
        'transfer_status' => 'transferring',
        'transfer_progress' => 50,
        'transfer_archive_size' => 100,
    ];

    if ($sha256 !== null) {
        $payload['transfer_archive_sha256'] = $sha256;
    }

    app(ServerTransferService::class)->handleProgress($transfer, $payload);

    $transfer->refresh();
    expect($transfer->status)->toBe('failed')
        ->and($transfer->error)->toBe('Transfer archive checksum is missing or invalid.')
        ->and($transfer->target_prepared_at)->toBeNull()
        ->and($fixture['server']->fresh()->status)->toBe('offline');

    Http::assertSent(fn (Request $request) => str_contains($request->url(), 'source-node.example.test:2800') && ($request['action'] ?? null) === 'cancel');
    Http::assertNotSent(fn (Request $request) => str_contains($request->url(), 'target-node.example.test:2800'));
})->with([
    'missing' => [null],
    'non-hex' => [str_repeat('g1', 32)],
    'wrong-length' => ['abcd'],
]);

test('initiateTransferToTarget marks transfer failed and cancels source if target allocation becomes assigned before transferring callback arrives', function () {
    Http::fake();
    $fixture = createTransferTestFixture();
    $fixture['server']->update(['status' => 'transferring']);

    $transfer = ServerTransfer::factory()->create([
        'server_id' => $fixture['server']->id,
        'source_node_id' => $fixture['sourceNode']->id,
        'target_node_id' => $fixture['targetNode']->id,
        'target_allocation_id' => $fixture['targetAllocation']->id,
        'status' => 'archiving',
    ]);

    $otherServer = Server::factory()->create([
        'node_id' => $fixture['targetNode']->id,
        'allocation_id' => $fixture['targetAllocation']->id,
        'cargo_id' => $fixture['cargo']->id,
        'user_id' => $fixture['user']->id,
    ]);
    $fixture['targetAllocation']->update(['server_id' => $otherServer->id]);

    app(ServerTransferService::class)->handleProgress($transfer, [
        'transfer_status' => 'transferring',
        'transfer_progress' => 50,
        'transfer_archive_size' => 100,
        'transfer_archive_sha256' => str_repeat('a1', 32),
    ]);

    $transfer->refresh();
    expect($transfer->status)->toBe('failed')
        ->and($transfer->error)->toBe('The selected allocation is already assigned to another server.')
        ->and($transfer->target_prepared_at)->toBeNull()
        ->and($fixture['server']->fresh()->status)->toBe('offline');

    Http::assertSent(fn (Request $request) => str_contains($request->url(), 'source-node.example.test:2800') && ($request['action'] ?? null) === 'cancel');
    Http::assertNotSent(fn (Request $request) => str_contains($request->url(), 'target-node.example.test:2800'));
});

test('initiateTransferToTarget aborts, restores server offline, records error, and cancels both daemons on prepare 500 or ConnectionException and push ConnectionException', function (string $scenario, string $expectedError) {
    Http::fake(function (Request $request) use ($scenario) {
        $action = (string) ($request['action'] ?? '');

        if ($scenario === 'prepare_500' && $action === 'prepare') {
            return Http::response(['message' => 'Target disk full'], 500);
        }

        if ($scenario === 'prepare_connection_exception' && $action === 'prepare') {
            throw new ConnectionException('Target unreachable');
        }

        if ($scenario === 'push_connection_exception' && $action === 'push') {
            throw new ConnectionException('Source unreachable');
        }

        return Http::response(['ok' => true], 200);
    });

    $fixture = createTransferTestFixture();
    $fixture['server']->update(['status' => 'transferring']);

    $transfer = ServerTransfer::factory()->create([
        'server_id' => $fixture['server']->id,
        'source_node_id' => $fixture['sourceNode']->id,
        'target_node_id' => $fixture['targetNode']->id,
        'target_allocation_id' => $fixture['targetAllocation']->id,
        'status' => 'archiving',
    ]);

    app(ServerTransferService::class)->handleProgress($transfer, [
        'transfer_status' => 'transferring',
        'transfer_progress' => 50,
        'transfer_archive_size' => 100,
        'transfer_archive_sha256' => str_repeat('ab', 32),
    ]);

    $transfer->refresh();
    expect($transfer->status)->toBe('failed')
        ->and($transfer->error)->toBe($expectedError)
        ->and($fixture['server']->fresh()->status)->toBe('offline');

    Http::assertSent(fn (Request $request) => str_contains($request->url(), 'source-node.example.test:2800') && ($request['action'] ?? null) === 'cancel');
    Http::assertSent(fn (Request $request) => str_contains($request->url(), 'target-node.example.test:2800') && ($request['action'] ?? null) === 'cancel');

    if ($scenario !== 'push_connection_exception') {
        Http::assertNotSent(fn (Request $request) => ($request['action'] ?? null) === 'push');
    }
})->with([
    'prepare http 500' => ['prepare_500', 'Target disk full'],
    'prepare connection exception' => ['prepare_connection_exception', 'Could not reach the target daemon to prepare the transfer.'],
    'push connection exception' => ['push_connection_exception', 'Could not instruct the source daemon to push the transfer archive.'],
]);

test('duplicate transferring callback after target_prepared_at is set updates progress without sending a second prepare or push', function () {
    Http::fake([
        'http://target-node.example.test:2800/api/daemon/servers/*/transfer' => Http::response(['ok' => true], 200),
        'http://source-node.example.test:2800/api/daemon/servers/*/transfer' => Http::response(['ok' => true], 200),
    ]);

    $fixture = createTransferTestFixture();
    $fixture['server']->update(['status' => 'transferring']);

    $transfer = ServerTransfer::factory()->create([
        'server_id' => $fixture['server']->id,
        'source_node_id' => $fixture['sourceNode']->id,
        'target_node_id' => $fixture['targetNode']->id,
        'target_allocation_id' => $fixture['targetAllocation']->id,
        'status' => 'archiving',
    ]);

    $service = app(ServerTransferService::class);
    $sha256 = str_repeat('cd', 32);

    $service->handleProgress($transfer, [
        'transfer_status' => 'transferring',
        'transfer_progress' => 45,
        'transfer_archive_size' => 1024,
        'transfer_archive_sha256' => $sha256,
    ]);

    expect($transfer->fresh()->target_prepared_at)->not->toBeNull();

    $service->handleProgress($transfer, [
        'transfer_status' => 'transferring',
        'transfer_progress' => 75,
        'transfer_bytes_done' => 768,
        'transfer_bytes_total' => 1024,
        'transfer_bytes_per_second' => 512,
        'transfer_archive_size' => 1024,
        'transfer_archive_sha256' => $sha256,
    ]);

    $transfer->refresh();
    expect($transfer->status)->toBe('transferring')
        ->and($transfer->progress)->toBe(75)
        ->and($transfer->bytes_done)->toBe(768);

    Http::assertSentCount(2);
});

test('ServerRuntimeUpdateService rejects transfer progress sent using the target node daemon secret', function () {
    Http::fake();
    $fixture = createTransferTestFixture();
    $fixture['server']->update(['status' => 'transferring']);

    $transfer = ServerTransfer::factory()->create([
        'server_id' => $fixture['server']->id,
        'source_node_id' => $fixture['sourceNode']->id,
        'target_node_id' => $fixture['targetNode']->id,
        'target_allocation_id' => $fixture['targetAllocation']->id,
        'status' => 'archiving',
        'progress' => 25,
    ]);

    expect(fn () => app(ServerRuntimeUpdateService::class)->record(
        'target-secret',
        $fixture['server'],
        transferProgressPayload($transfer, $fixture['targetNode'], [
            'transfer_status' => 'transferring',
            'transfer_progress' => 60,
            'transfer_archive_size' => 1024,
            'transfer_archive_sha256' => str_repeat('ef', 32),
        ]),
    ))->toThrow(InvalidArgumentException::class, 'The server does not belong to this node.');

    expect($transfer->fresh()->status)->toBe('archiving')
        ->and($transfer->fresh()->progress)->toBe(25)
        ->and($fixture['server']->fresh()->status)->toBe('transferring');
    Http::assertNothingSent();
});

test('ServerRuntimeUpdateService ignores transfer updates whose transfer_id belongs to a different server', function () {
    Http::fake();
    Queue::fake();
    $fixture = createTransferTestFixture();

    $otherAllocation = Allocation::factory()->create(['node_id' => $fixture['sourceNode']->id, 'server_id' => null]);
    $otherServer = Server::factory()->create([
        'node_id' => $fixture['sourceNode']->id,
        'allocation_id' => $otherAllocation->id,
        'cargo_id' => $fixture['cargo']->id,
        'user_id' => $fixture['user']->id,
        'status' => 'transferring',
    ]);
    $otherAllocation->update(['server_id' => $otherServer->id]);

    $otherTransfer = ServerTransfer::factory()->create([
        'server_id' => $otherServer->id,
        'source_node_id' => $fixture['sourceNode']->id,
        'target_node_id' => $fixture['targetNode']->id,
        'target_allocation_id' => $fixture['targetAllocation']->id,
        'status' => 'transferring',
        'progress' => 40,
        'target_prepared_at' => now(),
    ]);

    $runtime = app(ServerRuntimeUpdateService::class);

    $runtime->record(
        'source-secret',
        $fixture['server'],
        transferProgressPayload($otherTransfer, $fixture['sourceNode'], [
            'transfer_status' => 'failed',
            'transfer_progress' => 0,
            'transfer_error' => 'Spoofed failure from another server',
        ]),
    );

    $runtime->record(
        'source-secret',
        $fixture['server'],
        transferProgressPayload($otherTransfer, $fixture['sourceNode'], [
            'transfer_status' => 'completed',
            'transfer_progress' => 100,
        ]),
    );

    $otherTransfer->refresh();
    expect($otherTransfer->status)->toBe('transferring')
        ->and($otherTransfer->progress)->toBe(40)
        ->and($otherTransfer->error)->toBeNull()
        ->and($otherServer->fresh()->node_id)->toBe($fixture['sourceNode']->id)
        ->and($otherServer->fresh()->status)->toBe('transferring')
        ->and($fixture['server']->fresh()->status)->toBe('offline');

    Queue::assertNothingPushed();
    Http::assertNothingSent();
});

test('ServerRuntimeUpdateService ignores progress and completion callbacks once transfer is already terminal', function (string $terminalStatus) {
    Http::fake();
    Queue::fake();

    if ($terminalStatus === 'completed') {
        $fixture = completedTransferFixture([
            'progress' => 100,
            'bytes_done' => 4096,
            'bytes_total' => 4096,
            'target_prepared_at' => now(),
        ]);
        $reportingNode = $fixture['targetNode'];
        $secret = 'target-secret';
        $expectedProgress = 100;
        $expectedError = null;
    } else {
        $fixture = createTransferTestFixture();
        $fixture['transfer'] = ServerTransfer::factory()->create([
            'server_id' => $fixture['server']->id,
            'source_node_id' => $fixture['sourceNode']->id,
            'target_node_id' => $fixture['targetNode']->id,
            'target_allocation_id' => $fixture['targetAllocation']->id,
            'status' => $terminalStatus,
            'progress' => 35,
            'error' => 'Initial terminal reason',
        ]);
        $reportingNode = $fixture['sourceNode'];
        $secret = 'source-secret';
        $expectedProgress = 35;
        $expectedError = 'Initial terminal reason';
    }

    $transfer = $fixture['transfer'];
    $runtime = app(ServerRuntimeUpdateService::class);

    $runtime->record(
        $secret,
        $fixture['server'],
        transferProgressPayload($transfer, $reportingNode, [
            'transfer_status' => 'extracting',
            'transfer_progress' => 88,
            'transfer_bytes_done' => 123,
            'transfer_error' => 'Late progress error',
        ]),
    );

    $runtime->record(
        $secret,
        $fixture['server'],
        transferProgressPayload($transfer, $reportingNode, [
            'transfer_status' => 'completed',
            'transfer_progress' => 100,
        ]),
    );

    $transfer->refresh();
    expect($transfer->status)->toBe($terminalStatus)
        ->and($transfer->progress)->toBe($expectedProgress)
        ->and($transfer->error)->toBe($expectedError)
        ->and($fixture['server']->fresh()->status)->toBe('offline');

    Queue::assertNothingPushed();
    Http::assertNothingSent();
})->with(['completed', 'failed', 'cancelled']);

test('ServerRuntimeUpdateService completed callback when server is no longer on source_node_id fails transfer, restores server offline, cancels target, and skips source cleanup', function () {
    Http::fake();
    Queue::fake();

    $fixture = createTransferTestFixture();
    $fixture['server']->update([
        'node_id' => $fixture['targetNode']->id,
        'status' => 'transferring',
    ]);

    $transfer = ServerTransfer::factory()->create([
        'server_id' => $fixture['server']->id,
        'source_node_id' => $fixture['sourceNode']->id,
        'target_node_id' => $fixture['targetNode']->id,
        'target_allocation_id' => $fixture['targetAllocation']->id,
        'status' => 'extracting',
        'progress' => 95,
        'target_prepared_at' => now(),
    ]);

    app(ServerRuntimeUpdateService::class)->record(
        'target-secret',
        $fixture['server'],
        transferProgressPayload($transfer, $fixture['targetNode'], [
            'transfer_status' => 'completed',
            'transfer_progress' => 100,
        ]),
    );

    $transfer->refresh();
    expect($transfer->status)->toBe('failed')
        ->and($transfer->error)->toBe('Server is no longer on the source node.')
        ->and($fixture['server']->fresh()->status)->toBe('offline')
        ->and($fixture['server']->fresh()->node_id)->toBe($fixture['targetNode']->id);

    Http::assertSent(fn (Request $request) => str_contains($request->url(), 'target-node.example.test:2800') && ($request['action'] ?? null) === 'cancel');
    Http::assertNotSent(fn (Request $request) => $request->method() === 'DELETE');
    Http::assertNotSent(fn (Request $request) => str_contains($request->url(), '/api/daemon/servers/sync'));
    Queue::assertNotPushed(CleanupTransferSource::class);
});
