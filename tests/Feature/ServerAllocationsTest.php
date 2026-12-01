<?php

use App\Models\Allocation;
use App\Models\AppSetting;
use App\Models\Cargo;
use App\Models\Location;
use App\Models\Node;
use App\Models\NodeCredential;
use App\Models\Server;
use App\Models\ServerTransfer;
use App\Models\User;
use App\Services\AppSettingsService;
use App\Services\ServerManagementService;
use Illuminate\Support\Facades\Http;
use Inertia\Testing\AssertableInertia as Assert;
use Symfony\Component\HttpKernel\Exception\HttpException;

use function Pest\Laravel\actingAs;
use function Pest\Laravel\delete;
use function Pest\Laravel\get;
use function Pest\Laravel\patch;
use function Pest\Laravel\post;

function allocationTestDependencies(): array
{
    $location = Location::factory()->create();
    $node = Node::factory()->create([
        'daemon_port' => 2800,
        'daemon_uuid' => '550e8400-e29b-41d4-a716-446655440000',
        'fqdn' => 'node.example.com',
        'location_id' => $location->id,
        'use_ssl' => true,
    ]);
    $cargo = Cargo::factory()->create();

    NodeCredential::factory()->create([
        'daemon_callback_token' => 'callback-token',
        'node_id' => $node->id,
    ]);

    $user = User::factory()->create();
    $primaryAllocation = Allocation::factory()->create([
        'bind_ip' => '0.0.0.0',
        'ip_alias' => 'play.example.test',
        'node_id' => $node->id,
        'port' => 25565,
    ]);

    $server = Server::factory()->create([
        'allocation_id' => $primaryAllocation->id,
        'cargo_id' => $cargo->id,
        'name' => 'Alpha',
        'node_id' => $node->id,
        'status' => 'offline',
        'user_id' => $user->id,
    ]);

    $primaryAllocation->update(['server_id' => $server->id]);

    return [
        'node' => $node,
        'primaryAllocation' => $primaryAllocation,
        'server' => $server,
        'user' => $user,
    ];
}

function enableAllocations(int $limit = 5): void
{
    AppSetting::query()->updateOrCreate(
        ['key' => AppSettingsService::ALLOCATIONS_ENABLED_KEY],
        ['value' => '1'],
    );
    AppSetting::query()->updateOrCreate(
        ['key' => AppSettingsService::ALLOCATIONS_LIMIT_KEY],
        ['value' => (string) $limit],
    );
}

test('server owner can view the allocations page', function () {
    $deps = allocationTestDependencies();

    actingAs($deps['user']);

    get("/server/{$deps['server']->id}/networking/allocations")
        ->assertOk()
        ->assertInertia(fn (Assert $page) => $page
            ->component('server/networking/allocations')
            ->where('server.id', $deps['server']->id)
            ->has('allocations', 1)
            ->where('allocations.0.is_primary', true)
            ->where('allocations.0.port', 25565));
});

test('admin can view allocations page for any server', function () {
    $deps = allocationTestDependencies();

    actingAs(User::factory()->create(['is_admin' => true]));

    get("/server/{$deps['server']->id}/networking/allocations")->assertOk();
});

test('other users cannot view the allocations page', function () {
    $deps = allocationTestDependencies();

    actingAs(User::factory()->create());

    get("/server/{$deps['server']->id}/networking/allocations")->assertForbidden();
});

test('server owner can add an allocation when enabled', function () {
    Http::fake([
        'https://node.example.com:2800/api/daemon/servers/sync' => Http::response(['ok' => true]),
    ]);

    $deps = allocationTestDependencies();
    enableAllocations();

    // Create an unassigned allocation on the same node
    $available = Allocation::factory()->create([
        'node_id' => $deps['node']->id,
        'port' => 25566,
        'server_id' => null,
    ]);

    actingAs($deps['user']);

    post("/server/{$deps['server']->id}/networking/allocations")
        ->assertRedirect()
        ->assertSessionHas('success', 'Allocation added.');

    $available->refresh();
    expect($available->server_id)->toBe($deps['server']->id);

    Http::assertSent(fn ($request) => $request->url() === 'https://node.example.com:2800/api/daemon/servers/sync'
        && collect($request['server']['allocations'])->pluck('port')->all() === [25565, 25566]);
});

test('cannot add allocation when feature is disabled', function () {
    $deps = allocationTestDependencies();

    actingAs($deps['user']);

    post("/server/{$deps['server']->id}/networking/allocations")->assertForbidden();
});

test('cannot exceed allocation limit', function () {
    $deps = allocationTestDependencies();
    enableAllocations(1);

    // Already has one extra allocation
    Allocation::factory()->create([
        'node_id' => $deps['node']->id,
        'server_id' => $deps['server']->id,
        'port' => 25566,
    ]);

    // An available one exists on the node
    Allocation::factory()->create([
        'node_id' => $deps['node']->id,
        'server_id' => null,
        'port' => 25567,
    ]);

    actingAs($deps['user']);

    post("/server/{$deps['server']->id}/networking/allocations")->assertUnprocessable();
});

test('returns error when no available allocations on node', function () {
    $deps = allocationTestDependencies();
    enableAllocations();

    actingAs($deps['user']);

    post("/server/{$deps['server']->id}/networking/allocations")
        ->assertRedirect()
        ->assertSessionHasErrors('allocation');
});

test('server owner can change primary allocation', function () {
    Http::fake([
        'https://node.example.com:2800/api/daemon/servers/sync' => Http::response(['ok' => true]),
    ]);

    $deps = allocationTestDependencies();
    $secondAllocation = Allocation::factory()->create([
        'node_id' => $deps['node']->id,
        'server_id' => $deps['server']->id,
        'port' => 25566,
    ]);

    actingAs($deps['user']);

    patch("/server/{$deps['server']->id}/networking/allocations/primary", [
        'allocation_id' => $secondAllocation->id,
    ])
        ->assertRedirect()
        ->assertSessionHas('success', 'Primary allocation updated. skyportd saved the new server state.');

    $deps['server']->refresh();
    expect($deps['server']->allocation_id)->toBe($secondAllocation->id);

    Http::assertSent(fn ($request) => $request->url() === 'https://node.example.com:2800/api/daemon/servers/sync'
        && $request['server']['allocation']['port'] === 25566);
});

test('changing primary preserves the old primary allocation', function () {
    Http::fake([
        'https://node.example.com:2800/api/daemon/servers/sync' => Http::response(['ok' => true]),
    ]);

    $deps = allocationTestDependencies();

    // Old primary has no server_id (simulates pre-migration data)
    $deps['primaryAllocation']->update(['server_id' => null]);

    $secondAllocation = Allocation::factory()->create([
        'node_id' => $deps['node']->id,
        'server_id' => $deps['server']->id,
        'port' => 25566,
    ]);

    actingAs($deps['user']);

    patch("/server/{$deps['server']->id}/networking/allocations/primary", [
        'allocation_id' => $secondAllocation->id,
    ])->assertRedirect();

    // The old primary should now have server_id stamped
    $deps['primaryAllocation']->refresh();
    expect($deps['primaryAllocation']->server_id)->toBe($deps['server']->id);

    // Both allocations should appear on the page
    get("/server/{$deps['server']->id}/networking/allocations")
        ->assertOk()
        ->assertInertia(fn (Assert $page) => $page
            ->has('allocations', 2));
});

test('cannot set primary to allocation not belonging to server', function () {
    $deps = allocationTestDependencies();
    $otherAllocation = Allocation::factory()->create([
        'node_id' => $deps['node']->id,
        'port' => 30000,
    ]);

    actingAs($deps['user']);

    patch("/server/{$deps['server']->id}/networking/allocations/primary", [
        'allocation_id' => $otherAllocation->id,
    ])->assertUnprocessable();
});

test('server owner can release a non-primary allocation', function () {
    Http::fake([
        'https://node.example.com:2800/api/daemon/servers/sync' => Http::response(['ok' => true]),
    ]);

    $deps = allocationTestDependencies();
    $secondAllocation = Allocation::factory()->create([
        'node_id' => $deps['node']->id,
        'server_id' => $deps['server']->id,
        'port' => 25566,
    ]);

    actingAs($deps['user']);

    delete("/server/{$deps['server']->id}/networking/allocations/{$secondAllocation->id}")
        ->assertRedirect()
        ->assertSessionHas('success', 'Allocation released.');

    $secondAllocation->refresh();
    expect($secondAllocation->server_id)->toBeNull()
        ->and(Allocation::query()->find($secondAllocation->id))->not->toBeNull();

    Http::assertSent(fn ($request) => $request->url() === 'https://node.example.com:2800/api/daemon/servers/sync'
        && collect($request['server']['allocations'])->pluck('port')->all() === [25565]);
});

test('cannot delete the primary allocation', function () {
    $deps = allocationTestDependencies();

    actingAs($deps['user']);

    delete("/server/{$deps['server']->id}/networking/allocations/{$deps['primaryAllocation']->id}")
        ->assertUnprocessable();
});

test('cannot delete allocation belonging to another server', function () {
    $deps = allocationTestDependencies();
    $otherAllocation = Allocation::factory()->create([
        'node_id' => $deps['node']->id,
        'port' => 30000,
    ]);

    actingAs($deps['user']);

    delete("/server/{$deps['server']->id}/networking/allocations/{$otherAllocation->id}")
        ->assertUnprocessable();
});

test('old owner cannot reclaim reassigned allocation after admin changes server primary allocation', function () {
    Http::fake([
        'https://node.example.com:2800/api/daemon/servers/sync' => Http::response(['ok' => true]),
    ]);

    $deps = allocationTestDependencies();
    $deps['node']->forceFill([
        'last_seen_at' => now(),
        'status' => 'enrolled',
    ])->save();

    $admin = User::factory()->create(['is_admin' => true]);
    $victim = User::factory()->create();
    $cargo = Cargo::factory()->create();

    $attackerServer = $deps['server'];
    $reassignedAllocation = $deps['primaryAllocation'];
    $replacementAllocation = Allocation::factory()->create([
        'node_id' => $deps['node']->id,
        'port' => 25570,
        'server_id' => null,
    ]);

    // Step 1: Admin moves attacker server from allocation X to allocation Y.
    actingAs($admin);
    patch("/admin/servers/{$attackerServer->id}", [
        'name' => $attackerServer->name,
        'user_id' => $attackerServer->user_id,
        'node_id' => $attackerServer->node_id,
        'cargo_id' => $attackerServer->cargo_id,
        'allocation_id' => $replacementAllocation->id,
        'memory_mib' => $attackerServer->memory_mib,
        'cpu_limit' => $attackerServer->cpu_limit,
        'disk_mib' => $attackerServer->disk_mib,
    ])->assertRedirect();

    expect($reassignedAllocation->fresh()?->server_id)->toBeNull();
    expect($replacementAllocation->fresh()?->server_id)->toBe($attackerServer->id);

    // Step 2: Admin assigns the freed allocation X to victim server B.
    post('/admin/servers', [
        'name' => 'Victim Server',
        'user_id' => $victim->id,
        'node_id' => $deps['node']->id,
        'cargo_id' => $cargo->id,
        'allocation_id' => $reassignedAllocation->id,
        'memory_mib' => 2048,
        'cpu_limit' => 100,
        'disk_mib' => 10240,
    ])->assertRedirect();

    $victimServer = Server::query()->where('name', 'Victim Server')->firstOrFail();
    expect($reassignedAllocation->fresh()?->server_id)->toBe($victimServer->id);

    // Step 3: Attacker attempts to reclaim allocation X via updatePrimary.
    Http::fake();
    actingAs($deps['user']);

    patch("/server/{$attackerServer->id}/networking/allocations/primary", [
        'allocation_id' => $reassignedAllocation->id,
    ])->assertUnprocessable();

    expect($attackerServer->fresh()?->allocation_id)->toBe($replacementAllocation->id);
    expect($victimServer->fresh()?->allocation_id)->toBe($reassignedAllocation->id);
    expect($reassignedAllocation->fresh()?->server_id)->toBe($victimServer->id);
    Http::assertNothingSent();
});

test('cannot hijack or release another servers primary allocation even with stale allocations.server_id', function () {
    Http::fake();

    $deps = allocationTestDependencies();
    $attackerServer = $deps['server'];
    $victim = User::factory()->create();

    $stolenAllocation = Allocation::factory()->create([
        'node_id' => $deps['node']->id,
        'port' => 25580,
        'server_id' => $attackerServer->id, // Stale split-brain pointer
    ]);

    $victimServer = Server::factory()->create([
        'allocation_id' => $stolenAllocation->id,
        'cargo_id' => $attackerServer->cargo_id,
        'name' => 'Victim',
        'node_id' => $deps['node']->id,
        'status' => 'running',
        'user_id' => $victim->id,
    ]);

    actingAs($deps['user']);

    // Stale allocation is hidden from attacker's allocation list
    get("/server/{$attackerServer->id}/networking/allocations")
        ->assertOk()
        ->assertInertia(fn (Assert $page) => $page
            ->has('allocations', 1)
            ->where('allocations.0.id', $deps['primaryAllocation']->id));

    // Attacker cannot reclaim it as primary
    patch("/server/{$attackerServer->id}/networking/allocations/primary", [
        'allocation_id' => $stolenAllocation->id,
    ])->assertUnprocessable();

    // Attacker cannot release it either
    delete("/server/{$attackerServer->id}/networking/allocations/{$stolenAllocation->id}")
        ->assertUnprocessable();

    expect($attackerServer->fresh()?->allocation_id)->toBe($deps['primaryAllocation']->id);
    expect($victimServer->fresh()?->allocation_id)->toBe($stolenAllocation->id);
    expect($stolenAllocation->fresh()?->server_id)->toBe($attackerServer->id);
    Http::assertNothingSent();
});

test('server created without explicit allocation_limit inherits global allocations limit', function () {
    Http::fake([
        'https://node.example.com:2800/api/daemon/servers/sync' => Http::response(['ok' => true]),
    ]);

    $deps = allocationTestDependencies();
    $deps['node']->forceFill([
        'status' => 'online',
        'last_seen_at' => now(),
    ])->save();
    enableAllocations(3);

    $admin = User::factory()->create(['is_admin' => true]);
    $primary = Allocation::factory()->create([
        'node_id' => $deps['node']->id,
        'port' => 25590,
        'server_id' => null,
    ]);
    $extra = Allocation::factory()->create([
        'node_id' => $deps['node']->id,
        'port' => 25591,
        'server_id' => null,
    ]);

    actingAs($admin);

    post('/admin/servers', [
        'name' => 'Global Limit Server',
        'user_id' => $deps['user']->id,
        'node_id' => $deps['node']->id,
        'cargo_id' => $deps['server']->cargo_id,
        'allocation_id' => $primary->id,
        'memory_mib' => 2048,
        'cpu_limit' => 100,
        'disk_mib' => 10240,
        'allocation_limit' => '',
    ])->assertRedirect();

    $created = Server::query()->where('name', 'Global Limit Server')->firstOrFail();
    expect($created->allocation_limit)->toBeNull();

    actingAs($deps['user']);

    get("/server/{$created->id}/networking/allocations")
        ->assertOk()
        ->assertInertia(fn (Assert $page) => $page
            ->where('allocationsEnabled', true)
            ->where('allocationsLimit', 3)
            ->where('usesGlobalLimit', true));

    post("/server/{$created->id}/networking/allocations")
        ->assertRedirect()
        ->assertSessionHas('success', 'Allocation added.');

    expect($extra->fresh()?->server_id)->toBe($created->id);
});

function reserveAllocationForTransfer(Allocation $allocation, string $status = 'transferring'): ServerTransfer
{
    $sourceNode = Node::factory()->create(['location_id' => Location::factory()->create()->id]);
    $transferring = Server::factory()->create([
        'allocation_id' => Allocation::factory()->create(['node_id' => $sourceNode->id])->id,
        'cargo_id' => Cargo::factory()->create()->id,
        'node_id' => $sourceNode->id,
        'status' => 'transferring',
        'user_id' => User::factory()->create()->id,
    ]);

    return ServerTransfer::factory()->create([
        'server_id' => $transferring->id,
        'source_node_id' => $sourceNode->id,
        'target_node_id' => $allocation->node_id,
        'target_allocation_id' => $allocation->id,
        'status' => $status,
    ]);
}

test('claiming an allocation never hands out an active transfer target', function () {
    Http::fake();
    $deps = allocationTestDependencies();
    enableAllocations();

    $reserved = Allocation::factory()->create([
        'node_id' => $deps['node']->id,
        'port' => 25570,
        'server_id' => null,
    ]);
    reserveAllocationForTransfer($reserved);

    actingAs($deps['user']);

    post("/server/{$deps['server']->id}/networking/allocations")
        ->assertRedirect()
        ->assertSessionHasErrors('allocation');

    expect($reserved->fresh()->server_id)->toBeNull();
});

test('allocations from finished transfers can be claimed again', function () {
    Http::fake();
    $deps = allocationTestDependencies();
    enableAllocations();

    $released = Allocation::factory()->create([
        'node_id' => $deps['node']->id,
        'port' => 25571,
        'server_id' => null,
    ]);
    reserveAllocationForTransfer($released, 'failed');

    actingAs($deps['user']);

    post("/server/{$deps['server']->id}/networking/allocations")
        ->assertRedirect()
        ->assertSessionHas('success', 'Allocation added.');

    expect($released->fresh()->server_id)->toBe($deps['server']->id);
});

test('admin cannot manually assign or create a server on an active transfer target', function () {
    Http::fake();
    $deps = allocationTestDependencies();
    $admin = User::factory()->create(['is_admin' => true]);

    $reserved = Allocation::factory()->create([
        'node_id' => $deps['node']->id,
        'port' => 25572,
        'server_id' => null,
    ]);
    reserveAllocationForTransfer($reserved);

    actingAs($admin);

    post("/admin/servers/{$deps['server']->id}/allocations", [
        'allocation_id' => $reserved->id,
    ])->assertStatus(422);

    expect($reserved->fresh()->server_id)->toBeNull()
        ->and(fn () => app(ServerManagementService::class)->ensureAllocationIsAvailable($reserved->id, $deps['node']->id))
        ->toThrow(HttpException::class);
});

test('viewing allocations does not mutate allocation ownership', function () {
    $deps = allocationTestDependencies();
    $deps['primaryAllocation']->update(['server_id' => null]);

    actingAs($deps['user']);

    get("/server/{$deps['server']->id}/networking/allocations")
        ->assertOk()
        ->assertInertia(fn (Assert $page) => $page
            ->has('allocations', 1)
            ->where('allocations.0.id', $deps['primaryAllocation']->id)
            ->where('allocations.0.is_primary', true));

    expect($deps['primaryAllocation']->fresh()->server_id)->toBeNull();
});

test('claiming an allocation backfills legacy primary allocation ownership', function () {
    Http::fake();
    $deps = allocationTestDependencies();
    enableAllocations();
    $deps['primaryAllocation']->update(['server_id' => null]);

    Allocation::factory()->create([
        'node_id' => $deps['node']->id,
        'port' => 25580,
        'server_id' => null,
    ]);

    actingAs($deps['user']);

    post("/server/{$deps['server']->id}/networking/allocations")
        ->assertSessionHas('success', 'Allocation added.');

    expect($deps['primaryAllocation']->fresh()->server_id)->toBe($deps['server']->id);
});
