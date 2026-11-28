<?php

use App\Contracts\DatabaseProvisioner;
use App\Models\DatabaseHost;
use App\Models\Location;
use App\Models\Node;
use App\Models\ServerDatabase;
use App\Models\User;
use Inertia\Testing\AssertableInertia as Assert;

use function Pest\Laravel\actingAs;
use function Pest\Laravel\delete;
use function Pest\Laravel\get;
use function Pest\Laravel\mock;
use function Pest\Laravel\patch;
use function Pest\Laravel\post;

test('non-admin cannot access or mutate admin database hosts', function () {
    $user = User::factory()->create(['is_admin' => false]);
    $host = DatabaseHost::factory()->create();

    actingAs($user);

    get('/admin/databases')->assertForbidden();
    post('/admin/databases', [])->assertForbidden();
    patch("/admin/databases/{$host->id}", [])->assertForbidden();
    post("/admin/databases/{$host->id}/test")->assertForbidden();
    delete("/admin/databases/{$host->id}")->assertForbidden();
    delete('/admin/databases/bulk-destroy', ['ids' => [$host->id]])->assertForbidden();
});

test('admin can view, search, and paginate database hosts without exposing passwords', function () {
    $admin = User::factory()->create(['is_admin' => true]);
    $location = Location::factory()->create();
    $node = Node::factory()->create(['location_id' => $location->id, 'name' => 'EU-1']);

    $host = DatabaseHost::factory()->create([
        'name' => 'Primary MariaDB',
        'host' => 'db1.example.com',
        'port' => 3306,
        'username' => 'skyport',
        'password' => 'TopSecretDbPassword123',
        'node_id' => $node->id,
    ]);

    foreach (range(1, 10) as $index) {
        DatabaseHost::factory()->create([
            'name' => "Extra Host {$index}",
            'updated_at' => now()->subMinutes($index + 1),
        ]);
    }

    actingAs($admin);

    $response = get('/admin/databases')
        ->assertOk()
        ->assertInertia(fn (Assert $page) => $page
            ->component('admin/databases')
            ->has('databaseHosts.data', 10)
            ->where('databaseHosts.total', 11)
            ->where('databaseHosts.data.0.name', 'Primary MariaDB')
            ->where('databaseHosts.data.0.node.name', 'EU-1')
            ->missing('databaseHosts.data.0.password'));

    expect($response->getContent())->not->toContain('TopSecretDbPassword123');

    get('/admin/databases?search=MariaDB')
        ->assertOk()
        ->assertInertia(fn (Assert $page) => $page
            ->has('databaseHosts.data', 1)
            ->where('databaseHosts.data.0.id', $host->id));

    get('/admin/databases?page=2')
        ->assertOk()
        ->assertInertia(fn (Assert $page) => $page
            ->where('databaseHosts.current_page', 2)
            ->has('databaseHosts.data', 1));
});

test('admin can create and update a database host while preserving blank password', function () {
    $admin = User::factory()->create(['is_admin' => true]);
    $location = Location::factory()->create();
    $node = Node::factory()->create(['location_id' => $location->id]);

    actingAs($admin);

    post('/admin/databases', [
        'name' => 'Local MySQL',
        'host' => '127.0.0.1',
        'port' => 3306,
        'username' => 'skyport_admin',
        'password' => 'InitialSecret1234',
        'max_databases' => 25,
        'node_id' => $node->id,
    ])
        ->assertRedirect()
        ->assertSessionHas('success', 'Database host created.');

    $host = DatabaseHost::query()->where('name', 'Local MySQL')->firstOrFail();

    expect($host->password)->toBe('InitialSecret1234');
    expect($host->max_databases)->toBe(25);
    expect($host->node_id)->toBe($node->id);
    expect($host->toArray())->not->toHaveKey('password');

    patch("/admin/databases/{$host->id}", [
        'name' => 'Local MySQL Updated',
        'host' => 'db.example.com',
        'port' => 3307,
        'username' => 'skyport_admin',
        'password' => '',
        'max_databases' => '',
        'node_id' => '',
    ])
        ->assertRedirect()
        ->assertSessionHas('success', 'Database host updated.');

    $host->refresh();

    expect($host->name)->toBe('Local MySQL Updated');
    expect($host->host)->toBe('db.example.com');
    expect($host->port)->toBe(3307);
    expect($host->password)->toBe('InitialSecret1234');
    expect($host->max_databases)->toBeNull();
    expect($host->node_id)->toBeNull();
});

test('admin database host rejects ssrf and malformed host addresses', function (string $badHost) {
    $admin = User::factory()->create(['is_admin' => true]);

    actingAs($admin);

    post('/admin/databases', [
        'name' => 'Bad Host',
        'host' => $badHost,
        'port' => 3306,
        'username' => 'skyport',
        'password' => 'SecretPass123456',
    ])->assertSessionHasErrors('host');

    expect(DatabaseHost::query()->where('name', 'Bad Host')->exists())->toBeFalse();
})->with([
    'imds ipv4' => '169.254.169.254',
    'metadata hostname' => 'metadata.google.internal',
    'url injection' => 'db.example.com:3306/foo',
    'unspecified ip' => '0.0.0.0',
]);

test('admin can test database host connection and surface errors safely', function () {
    $admin = User::factory()->create(['is_admin' => true]);
    $host = DatabaseHost::factory()->create();

    $provisioner = mock(DatabaseProvisioner::class);
    $provisioner->shouldReceive('testConnection')
        ->once()
        ->withArgs(fn (DatabaseHost $target): bool => $target->id === $host->id);

    actingAs($admin);

    post("/admin/databases/{$host->id}/test")
        ->assertRedirect()
        ->assertSessionHas('success', 'Connection to database host succeeded.');

    $failingProvisioner = mock(DatabaseProvisioner::class);
    $failingProvisioner->shouldReceive('testConnection')
        ->once()
        ->andThrow(new RuntimeException('Connection refused'));

    post("/admin/databases/{$host->id}/test")
        ->assertRedirect()
        ->assertSessionHasErrors('host');
});

test('admin cannot delete a database host with active server databases', function () {
    $admin = User::factory()->create(['is_admin' => true]);
    $host = DatabaseHost::factory()->create();
    $database = ServerDatabase::factory()->create([
        'database_host_id' => $host->id,
    ]);

    actingAs($admin);

    delete("/admin/databases/{$host->id}")
        ->assertRedirect()
        ->assertSessionHasErrors('host');

    delete('/admin/databases/bulk-destroy', [
        'ids' => [$host->id],
    ])
        ->assertRedirect()
        ->assertSessionHasErrors('host');

    expect(DatabaseHost::query()->find($host->id))->not->toBeNull();

    $database->delete();

    delete("/admin/databases/{$host->id}")
        ->assertRedirect()
        ->assertSessionHas('success', 'Database host deleted.');

    expect(DatabaseHost::query()->find($host->id))->toBeNull();
});

test('admin can bulk delete unused database hosts', function () {
    $admin = User::factory()->create(['is_admin' => true]);
    $hosts = DatabaseHost::factory()->count(2)->create();

    actingAs($admin);

    delete('/admin/databases/bulk-destroy', [
        'ids' => $hosts->pluck('id')->all(),
    ])
        ->assertRedirect()
        ->assertSessionHas('success', '2 database hosts deleted.');

    expect(DatabaseHost::query()->whereIn('id', $hosts->pluck('id'))->count())->toBe(0);
});
