<?php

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
use App\Services\ServerTransferService;
use Illuminate\Http\Client\Request;
use Illuminate\Support\Facades\Bus;
use Illuminate\Support\Facades\Http;

function cleanupTestFixture(array $transferAttributes = []): array
{
    $location = Location::factory()->create();

    $sourceNode = Node::factory()->create([
        'location_id' => $location->id,
        'fqdn' => 'cleanup-source.example.test',
        'daemon_port' => 2800,
        'daemon_uuid' => '550e8400-e29b-41d4-a716-446655440301',
        'use_ssl' => false,
        'status' => 'online',
        'last_seen_at' => now(),
    ]);
    NodeCredential::factory()->create([
        'node_id' => $sourceNode->id,
        'daemon_secret_hash' => hash('sha256', 'cleanup-source-secret'),
        'daemon_callback_token' => 'cleanup-source-callback-token',
    ]);

    $targetNode = Node::factory()->create([
        'location_id' => $location->id,
        'fqdn' => 'cleanup-target.example.test',
        'daemon_port' => 2800,
        'daemon_uuid' => '550e8400-e29b-41d4-a716-446655440302',
        'use_ssl' => false,
        'status' => 'online',
        'last_seen_at' => now(),
    ]);
    NodeCredential::factory()->create([
        'node_id' => $targetNode->id,
        'daemon_secret_hash' => hash('sha256', 'cleanup-target-secret'),
        'daemon_callback_token' => 'cleanup-target-callback-token',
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
        'node_id' => $targetNode->id,
        'allocation_id' => $targetAllocation->id,
        'cargo_id' => $cargo->id,
        'user_id' => $user->id,
        'status' => 'offline',
    ]);
    $targetAllocation->update(['server_id' => $server->id]);

    $transfer = ServerTransfer::factory()->create([
        'server_id' => $server->id,
        'source_node_id' => $sourceNode->id,
        'target_node_id' => $targetNode->id,
        'target_allocation_id' => $targetAllocation->id,
        'status' => 'completed',
        'progress' => 100,
        ...$transferAttributes,
    ]);

    return compact(
        'location',
        'sourceNode',
        'targetNode',
        'sourceAllocation',
        'targetAllocation',
        'cargo',
        'user',
        'server',
        'transfer',
    );
}

function recordCleanupHeartbeat(Node $node, string $secret = 'cleanup-source-secret'): void
{
    app(NodeHeartbeatService::class)->record($secret, [
        'uuid' => $node->daemon_uuid,
        'version' => '1.0.0',
        'protocol_version' => config('app.protocol_version'),
    ]);
}

test('CleanupTransferSource follows the exponential backoff schedule across attempts 1 to 7 and stops releasing on attempt 8', function () {
    Http::fake([
        'http://cleanup-source.example.test:2800/*' => Http::response(['message' => 'Node busy'], 503),
    ]);

    $fixture = cleanupTestFixture();
    $service = app(ServerTransferService::class);
    $expectedBackoff = [
        1 => 15,
        2 => 30,
        3 => 60,
        4 => 120,
        5 => 300,
        6 => 600,
        7 => 1200,
    ];

    expect((new CleanupTransferSource($fixture['transfer']->id))->tries)->toBe(8);

    foreach ($expectedBackoff as $attempt => $delaySeconds) {
        $job = (new CleanupTransferSource($fixture['transfer']->id))->withFakeQueueInteractions();
        $job->job->attempts = $attempt;
        $job->handle($service);

        $job->assertReleased(delay: $delaySeconds);
    }

    $finalJob = (new CleanupTransferSource($fixture['transfer']->id))->withFakeQueueInteractions();
    $finalJob->job->attempts = 8;
    $finalJob->handle($service);

    $finalJob->assertNotReleased();
    expect($fixture['transfer']->fresh()->source_cleanup_attempts)->toBe(8)
        ->and($fixture['transfer']->fresh()->source_cleaned_at)->toBeNull();
});

test('CleanupTransferSource is a no-op for missing, already-cleaned, or non-completed transfers', function (string $scenario) {
    Http::fake();

    $transferId = match ($scenario) {
        'missing' => 999999,
        'already_cleaned' => cleanupTestFixture([
            'source_cleaned_at' => now(),
            'source_cleanup_outcome' => ServerTransfer::CLEANUP_REMOVED,
        ])['transfer']->id,
        'failed' => cleanupTestFixture([
            'status' => 'failed',
            'progress' => 45,
        ])['transfer']->id,
        'cancelled' => cleanupTestFixture([
            'status' => 'cancelled',
            'progress' => 20,
        ])['transfer']->id,
    };

    $job = (new CleanupTransferSource($transferId))->withFakeQueueInteractions();
    $job->handle(app(ServerTransferService::class));

    $job->assertNotReleased();
    Http::assertNothingSent();
})->with([
    'missing transfer id' => ['missing'],
    'already cleaned transfer' => ['already_cleaned'],
    'failed transfer' => ['failed'],
    'cancelled transfer' => ['cancelled'],
]);

test('NodeHeartbeatService dispatches cleanup only for eligible stale completed transfers on the source node', function () {
    $this->freezeTime();
    Bus::fake([CleanupTransferSource::class]);

    $fixture = cleanupTestFixture();
    $sourceNode = $fixture['sourceNode'];
    $targetNode = $fixture['targetNode'];

    $makeTransfer = function (array $attributes, ?int $overrideSourceNodeId = null, ?int $overrideTargetNodeId = null) use ($fixture, $sourceNode, $targetNode): ServerTransfer {
        $srcId = $overrideSourceNodeId ?? $sourceNode->id;
        $dstId = $overrideTargetNodeId ?? $targetNode->id;
        $alloc = Allocation::factory()->create(['node_id' => $dstId, 'server_id' => null]);

        $transfer = ServerTransfer::factory()->create([
            'server_id' => $fixture['server']->id,
            'source_node_id' => $srcId,
            'target_node_id' => $dstId,
            'target_allocation_id' => $alloc->id,
            'status' => 'completed',
            'progress' => 100,
            ...$attributes,
        ]);

        return $transfer;
    };

    // Reuse fixture's initial transfer as a recent completed transfer (< 5 minutes old).
    $tooRecent = $fixture['transfer'];
    $tooRecent->forceFill([
        'created_at' => now()->subMinutes(4),
        'updated_at' => now()->subMinutes(4)->subSeconds(59),
    ])->save();

    // Eligible: exact 5-minute updated_at boundary and within 30-day created_at window.
    $eligibleAtFiveMin = $makeTransfer([]);
    $eligibleAtFiveMin->forceFill([
        'created_at' => now()->subHours(2),
        'updated_at' => now()->subMinutes(5),
    ])->save();

    // Eligible: exact 30-day created_at boundary.
    $eligibleAtThirtyDays = $makeTransfer([]);
    $eligibleAtThirtyDays->forceFill([
        'created_at' => now()->subDays(30),
        'updated_at' => now()->subMinutes(10),
    ])->save();

    // Ineligible: failed transfer.
    $failed = $makeTransfer(['status' => 'failed']);
    $failed->forceFill([
        'created_at' => now()->subHours(1),
        'updated_at' => now()->subMinutes(10),
    ])->save();

    // Ineligible: cancelled transfer.
    $cancelled = $makeTransfer(['status' => 'cancelled']);
    $cancelled->forceFill([
        'created_at' => now()->subHours(1),
        'updated_at' => now()->subMinutes(10),
    ])->save();

    // Ineligible: active transfer.
    $active = $makeTransfer(['status' => 'transferring']);
    $active->forceFill([
        'created_at' => now()->subHours(1),
        'updated_at' => now()->subMinutes(10),
    ])->save();

    // Ineligible: already cleaned.
    $alreadyCleaned = $makeTransfer([
        'source_cleaned_at' => now()->subMinutes(15),
        'source_cleanup_outcome' => ServerTransfer::CLEANUP_REMOVED,
    ]);
    $alreadyCleaned->forceFill([
        'created_at' => now()->subHours(1),
        'updated_at' => now()->subMinutes(10),
    ])->save();

    // Ineligible: created older than 30 days.
    $tooOld = $makeTransfer([]);
    $tooOld->forceFill([
        'created_at' => now()->subDays(30)->subSecond(),
        'updated_at' => now()->subMinutes(10),
    ])->save();

    // Ineligible: belongs to a different source node (even though target_node_id is $sourceNode).
    $otherSourceNode = $makeTransfer([], $targetNode->id, $sourceNode->id);
    $otherSourceNode->forceFill([
        'created_at' => now()->subHours(1),
        'updated_at' => now()->subMinutes(10),
    ])->save();

    recordCleanupHeartbeat($sourceNode);

    Bus::assertDispatchedTimes(CleanupTransferSource::class, 2);
    Bus::assertDispatched(CleanupTransferSource::class, fn (CleanupTransferSource $job): bool => $job->transferId === $eligibleAtFiveMin->id);
    Bus::assertDispatched(CleanupTransferSource::class, fn (CleanupTransferSource $job): bool => $job->transferId === $eligibleAtThirtyDays->id);

    foreach ([$tooRecent, $failed, $cancelled, $active, $alreadyCleaned, $tooOld, $otherSourceNode] as $ignored) {
        Bus::assertNotDispatched(CleanupTransferSource::class, fn (CleanupTransferSource $job): bool => $job->transferId === $ignored->id);
    }
});

test('cleanupSource marks CLEANUP_KEPT and clears prior error when the server returned to source_node_id', function () {
    Http::fake();
    $fixture = cleanupTestFixture([
        'source_cleanup_attempts' => 2,
        'source_cleanup_error' => 'Could not reach the source node.',
    ]);
    $fixture['server']->update([
        'node_id' => $fixture['sourceNode']->id,
        'allocation_id' => $fixture['sourceAllocation']->id,
    ]);

    $done = app(ServerTransferService::class)->cleanupSource($fixture['transfer']);

    expect($done)->toBeTrue();
    Http::assertNothingSent();

    $transfer = $fixture['transfer']->fresh();
    expect($transfer->source_cleaned_at)->not->toBeNull()
        ->and($transfer->source_cleanup_outcome)->toBe(ServerTransfer::CLEANUP_KEPT)
        ->and($transfer->source_cleanup_error)->toBeNull()
        ->and($transfer->source_cleanup_attempts)->toBe(2)
        ->and($transfer->sourceCleanupState())->toBe(ServerTransfer::CLEANUP_KEPT);
});

test('cleanupSource waits without purging or incrementing attempts while any returning transfer is active', function (string $activeStatus) {
    Http::fake();
    $fixture = cleanupTestFixture();

    ServerTransfer::factory()->create([
        'server_id' => $fixture['server']->id,
        'source_node_id' => $fixture['targetNode']->id,
        'target_node_id' => $fixture['sourceNode']->id,
        'target_allocation_id' => $fixture['sourceAllocation']->id,
        'status' => $activeStatus,
    ]);

    $done = app(ServerTransferService::class)->cleanupSource($fixture['transfer']);

    expect($done)->toBeFalse();
    Http::assertNothingSent();

    $transfer = $fixture['transfer']->fresh();
    expect($transfer->source_cleaned_at)->toBeNull()
        ->and($transfer->source_cleanup_attempts)->toBe(0)
        ->and($transfer->source_cleanup_error)->toBeNull()
        ->and($transfer->sourceCleanupState())->toBe('pending');
})->with(ServerTransfer::ACTIVE_STATUSES);

test('cleanupSource proceeds with purge when a returning transfer is terminal', function () {
    Http::fake([
        'http://cleanup-source.example.test:2800/*' => Http::response(['ok' => true, 'volume_purged' => true]),
    ]);
    $fixture = cleanupTestFixture();

    ServerTransfer::factory()->create([
        'server_id' => $fixture['server']->id,
        'source_node_id' => $fixture['targetNode']->id,
        'target_node_id' => $fixture['sourceNode']->id,
        'target_allocation_id' => $fixture['sourceAllocation']->id,
        'status' => 'cancelled',
    ]);

    $done = app(ServerTransferService::class)->cleanupSource($fixture['transfer']);

    expect($done)->toBeTrue();
    Http::assertSent(fn (Request $request): bool => $request->method() === 'DELETE'
        && $request->url() === "http://cleanup-source.example.test:2800/api/daemon/servers/{$fixture['server']->id}");

    $transfer = $fixture['transfer']->fresh();
    expect($transfer->source_cleaned_at)->not->toBeNull()
        ->and($transfer->source_cleanup_outcome)->toBe(ServerTransfer::CLEANUP_REMOVED);
});

test('cleanupSource handles daemon 500, 409, and non-JSON responses cleanly by incrementing source_cleanup_attempts', function () {
    Http::fake([
        'http://cleanup-source.example.test:2800/*' => Http::sequence()
            ->push(['message' => 'Internal daemon failure while removing files.'], 500)
            ->push(['message' => 'Server transfer is still active on source node.'], 409)
            ->push('<html><body>500 Bad Gateway</body></html>', 500, ['Content-Type' => 'text/html'])
            ->push('', 502),
    ]);

    $fixture = cleanupTestFixture();
    $service = app(ServerTransferService::class);
    $transfer = $fixture['transfer'];

    $expectedErrors = [
        1 => 'Internal daemon failure while removing files.',
        2 => 'Server transfer is still active on source node.',
        3 => 'The source node returned HTTP 500.',
        4 => 'The source node returned HTTP 502.',
    ];

    foreach ($expectedErrors as $expectedAttempts => $expectedError) {
        expect($service->cleanupSource($transfer))->toBeFalse();

        $transfer->refresh();
        expect($transfer->source_cleaned_at)->toBeNull()
            ->and($transfer->source_cleanup_outcome)->toBeNull()
            ->and($transfer->source_cleanup_attempts)->toBe($expectedAttempts)
            ->and($transfer->source_cleanup_error)->toBe($expectedError)
            ->and($transfer->sourceCleanupState())->toBe('retrying');
    }

    Http::assertSentCount(4);
});
