<?php

use App\Http\Requests\Daemon\UpdateServerRuntimeRequest;
use App\Models\Allocation;
use App\Models\Cargo;
use App\Models\Location;
use App\Models\Node;
use App\Models\NodeCredential;
use App\Models\Server;
use App\Models\ServerTransfer;
use App\Models\User;
use App\Services\PanelVersionService;
use App\Services\ServerRuntimeUpdateService;
use App\Services\ServerTransferService;
use Illuminate\Http\Client\Request;
use Illuminate\Support\Facades\Http;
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
