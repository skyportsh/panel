<?php

use App\Models\Allocation;
use App\Models\Backup;
use App\Models\Cargo;
use App\Models\Location;
use App\Models\Node;
use App\Models\NodeCredential;
use App\Models\Server;
use App\Models\User;
use Illuminate\Support\Facades\Http;
use Inertia\Testing\AssertableInertia as Assert;

use function Pest\Laravel\actingAs;
use function Pest\Laravel\delete;
use function Pest\Laravel\get;
use function Pest\Laravel\post;

function backupTestDependencies(): array
{
    $location = Location::factory()->create();
    $node = Node::factory()->create([
        'daemon_port' => 2800,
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
    $server = Server::factory()->create([
        'allocation_id' => Allocation::factory()->create(['node_id' => $node->id])->id,
        'cargo_id' => $cargo->id,
        'name' => 'Alpha',
        'node_id' => $node->id,
        'status' => 'running',
        'user_id' => $user->id,
        'backup_limit' => 3,
    ]);

    return [
        'server' => $server,
        'user' => $user,
    ];
}

test('server owner can view the backups page', function () {
    $deps = backupTestDependencies();

    actingAs($deps['user']);

    get("/server/{$deps['server']->id}/backups")
        ->assertOk()
        ->assertInertia(fn (Assert $page) => $page
            ->component('server/backups')
            ->where('server.backup_limit', 3)
            ->has('backups', 0));
});

test('server owner can create a backup', function () {
    Http::fake();
    $deps = backupTestDependencies();

    actingAs($deps['user']);

    post("/server/{$deps['server']->id}/backups", [
        'name' => 'My Backup',
    ])
        ->assertRedirect()
        ->assertSessionHas('success', 'Backup is being created.');

    expect(Backup::query()->where('server_id', $deps['server']->id)->count())->toBe(1);

    $backup = Backup::query()->where('server_id', $deps['server']->id)->first();
    expect($backup->name)->toBe('My Backup');
    expect($backup->status)->toBe('creating');
});

test('cannot exceed backup limit', function () {
    Http::fake();
    $deps = backupTestDependencies();

    Backup::factory()->count(3)->create([
        'server_id' => $deps['server']->id,
        'status' => 'completed',
    ]);

    actingAs($deps['user']);

    post("/server/{$deps['server']->id}/backups", [
        'name' => 'Over Limit',
    ])->assertSessionHasErrors('name');
});

test('cannot create backup when limit is 0', function () {
    Http::fake();
    $deps = backupTestDependencies();
    $deps['server']->update(['backup_limit' => 0]);

    actingAs($deps['user']);

    post("/server/{$deps['server']->id}/backups", [
        'name' => 'Should Fail',
    ])->assertSessionHasErrors('name');
});

test('server owner can delete a backup', function () {
    Http::fake();
    $deps = backupTestDependencies();
    $backup = Backup::factory()->create([
        'server_id' => $deps['server']->id,
    ]);

    actingAs($deps['user']);

    delete("/server/{$deps['server']->id}/backups/{$backup->id}")
        ->assertRedirect()
        ->assertSessionHas('success', 'Backup deleted.');

    expect(Backup::query()->find($backup->id))->toBeNull();
});

test('server owner can restore a backup', function () {
    Http::fake();
    $deps = backupTestDependencies();
    $backup = Backup::factory()->create([
        'server_id' => $deps['server']->id,
        'status' => 'completed',
    ]);

    actingAs($deps['user']);

    post("/server/{$deps['server']->id}/backups/{$backup->id}/restore")
        ->assertRedirect()
        ->assertSessionHas('success', 'Backup is being restored. Server files will be replaced.');

    $backup->refresh();
    expect($backup->status)->toBe('restoring');
});

test('cannot restore a non-completed backup', function () {
    Http::fake();
    $deps = backupTestDependencies();
    $backup = Backup::factory()->create([
        'server_id' => $deps['server']->id,
        'status' => 'creating',
    ]);

    actingAs($deps['user']);

    post("/server/{$deps['server']->id}/backups/{$backup->id}/restore")
        ->assertUnprocessable();
});

test('backups are listed on the page', function () {
    $deps = backupTestDependencies();

    Backup::factory()->count(2)->create([
        'server_id' => $deps['server']->id,
    ]);

    actingAs($deps['user']);

    get("/server/{$deps['server']->id}/backups")
        ->assertOk()
        ->assertInertia(fn (Assert $page) => $page->has('backups', 2));
});

test('cannot exceed backup limit when backups are in restoring status', function () {
    Http::fake();
    $deps = backupTestDependencies();

    Backup::factory()->count(2)->create([
        'server_id' => $deps['server']->id,
        'status' => 'completed',
    ]);
    Backup::factory()->create([
        'server_id' => $deps['server']->id,
        'status' => 'restoring',
    ]);

    actingAs($deps['user']);

    post("/server/{$deps['server']->id}/backups", [
        'name' => 'Bypass Attempt',
    ])->assertSessionHasErrors('name');

    expect(Backup::query()->where('server_id', $deps['server']->id)->count())->toBe(3);
});

test('cannot bypass backup limit by restoring an existing backup before creating another', function () {
    Http::fake();
    $deps = backupTestDependencies();
    $deps['server']->update(['backup_limit' => 1]);

    $backup = Backup::factory()->create([
        'server_id' => $deps['server']->id,
        'status' => 'completed',
    ]);

    actingAs($deps['user']);

    post("/server/{$deps['server']->id}/backups/{$backup->id}/restore")
        ->assertRedirect()
        ->assertSessionHas('success');

    expect($backup->fresh()->status)->toBe('restoring');

    post("/server/{$deps['server']->id}/backups", [
        'name' => 'Second Backup During Restore',
    ])->assertSessionHasErrors('name');

    expect(Backup::query()->where('server_id', $deps['server']->id)->count())->toBe(1);
});

test('creating backups count toward backup limit while failed backups do not', function () {
    Http::fake();
    $deps = backupTestDependencies();
    $deps['server']->update(['backup_limit' => 2]);

    Backup::factory()->create([
        'server_id' => $deps['server']->id,
        'status' => 'creating',
    ]);
    Backup::factory()->create([
        'server_id' => $deps['server']->id,
        'status' => 'failed',
    ]);

    actingAs($deps['user']);

    // 1 creating + 1 failed on limit 2 => allowed
    post("/server/{$deps['server']->id}/backups", [
        'name' => 'Second Active Backup',
    ])
        ->assertRedirect()
        ->assertSessionHas('success', 'Backup is being created.');

    // Now 2 creating + 1 failed on limit 2 => blocked
    post("/server/{$deps['server']->id}/backups", [
        'name' => 'Third Active Backup',
    ])->assertSessionHasErrors('name');

    expect(Backup::query()->where('server_id', $deps['server']->id)->whereIn('status', Backup::QUOTA_STATUSES)->count())->toBe(2);
});

test('cannot restore a backup that is already restoring', function () {
    Http::fake();
    $deps = backupTestDependencies();
    $backup = Backup::factory()->create([
        'server_id' => $deps['server']->id,
        'status' => 'restoring',
    ]);

    actingAs($deps['user']);

    post("/server/{$deps['server']->id}/backups/{$backup->id}/restore")
        ->assertUnprocessable();
});

test('cannot delete an active creating or restoring backup', function (string $status) {
    Http::fake();
    $deps = backupTestDependencies();
    $backup = Backup::factory()->create([
        'server_id' => $deps['server']->id,
        'status' => $status,
    ]);

    actingAs($deps['user']);

    delete("/server/{$deps['server']->id}/backups/{$backup->id}")
        ->assertUnprocessable();

    expect(Backup::query()->find($backup->id))->not->toBeNull();
})->with(['creating', 'restoring']);

test('can delete a stale in-progress backup after timeout', function (string $status) {
    Http::fake();
    $deps = backupTestDependencies();
    $backup = Backup::factory()->create([
        'server_id' => $deps['server']->id,
        'status' => $status,
        'updated_at' => now()->subMinutes(31),
    ]);

    actingAs($deps['user']);

    delete("/server/{$deps['server']->id}/backups/{$backup->id}")
        ->assertRedirect()
        ->assertSessionHas('success', 'Backup deleted.');

    expect(Backup::query()->find($backup->id))->toBeNull();
})->with(['creating', 'restoring']);

test('can delete a failed backup', function () {
    Http::fake();
    $deps = backupTestDependencies();
    $backup = Backup::factory()->create([
        'server_id' => $deps['server']->id,
        'status' => 'failed',
    ]);

    actingAs($deps['user']);

    delete("/server/{$deps['server']->id}/backups/{$backup->id}")
        ->assertRedirect()
        ->assertSessionHas('success', 'Backup deleted.');

    expect(Backup::query()->find($backup->id))->toBeNull();
});
