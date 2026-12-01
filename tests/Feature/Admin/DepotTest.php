<?php

use App\Models\Cargo;
use App\Models\Server;
use App\Models\User;
use Inertia\Testing\AssertableInertia as Assert;

use function Pest\Laravel\actingAs;
use function Pest\Laravel\delete;
use function Pest\Laravel\get;
use function Pest\Laravel\post;

test('cargo index exposes the depot catalog payload', function () {
    $admin = User::factory()->create(['is_admin' => true]);

    actingAs($admin);

    get('/admin/cargo')
        ->assertOk()
        ->assertInertia(
            fn (Assert $page) => $page
                ->component('admin/cargo')
                ->has('depot.items')
                ->has('depot.categories')
                ->where('depot.source_url', config('depot.source_url')),
        );
});

test('admin can install a depot entry as a cargo', function () {
    $admin = User::factory()->create(['is_admin' => true]);

    actingAs($admin);

    post('/admin/depot/minecraft-paper/install')->assertRedirect();

    $cargo = Cargo::query()->where('slug', 'minecraft-paper')->first();

    expect($cargo)->not->toBeNull();
    expect($cargo?->name)->toBe('Minecraft: Paper');
    expect($cargo?->source_type)->toBe('native');
    expect($cargo?->install_container)->toBe(
        'ghcr.io/skyportsh/installers:debian',
    );
    expect($cargo?->definition['variables'])->not->toBeEmpty();
});

test('installing the same depot entry twice is idempotent', function () {
    $admin = User::factory()->create(['is_admin' => true]);

    actingAs($admin);

    post('/admin/depot/minecraft-vanilla/install')->assertRedirect();
    post('/admin/depot/minecraft-vanilla/install')->assertRedirect();

    expect(
        Cargo::query()->where('slug', 'minecraft-vanilla')->count(),
    )->toBe(1);
});

test('admin can remove a depot cargo via the depot endpoint', function () {
    $admin = User::factory()->create(['is_admin' => true]);

    actingAs($admin);

    post('/admin/depot/runtime-nodejs/install')->assertRedirect();

    expect(
        Cargo::query()->where('slug', 'nodejs-generic')->exists(),
    )->toBeTrue();

    delete('/admin/depot/runtime-nodejs')->assertRedirect();

    expect(
        Cargo::query()->where('slug', 'nodejs-generic')->exists(),
    )->toBeFalse();
});

test('unknown depot key returns a validation error', function () {
    $admin = User::factory()->create(['is_admin' => true]);

    actingAs($admin);

    post('/admin/depot/does-not-exist/install')
        ->assertRedirect()
        ->assertSessionHasErrors('key');
});

test('non-admin cannot install from depot', function () {
    $user = User::factory()->create(['is_admin' => false]);

    actingAs($user);

    post('/admin/depot/minecraft-vanilla/install')->assertForbidden();
});

test('admin cannot remove a depot cargo that has servers', function () {
    $admin = User::factory()->create(['is_admin' => true]);

    actingAs($admin);

    post('/admin/depot/runtime-python/install')->assertRedirect();

    $cargo = Cargo::query()->where('slug', 'python-generic')->first();
    Server::factory()->create(['cargo_id' => $cargo->id]);

    delete('/admin/depot/runtime-python')
        ->assertRedirect()
        ->assertSessionHasErrors('key');

    expect(
        Cargo::query()->where('slug', 'python-generic')->exists(),
    )->toBeTrue();
});

test('depot installed map reflects already installed entries', function () {
    $admin = User::factory()->create(['is_admin' => true]);

    actingAs($admin);

    post('/admin/depot/game-rust/install')->assertRedirect();

    get('/admin/cargo')
        ->assertOk()
        ->assertInertia(
            fn (Assert $page) => $page->where(
                'depot.installed.rust',
                fn ($value) => is_int($value) && $value > 0,
            ),
        );
});

test('admin can install the proxy and mod loader depot entries', function (string $key, string $slug, string $stop, bool $needsEula) {
    $admin = User::factory()->create(['is_admin' => true]);

    actingAs($admin);

    post("/admin/depot/{$key}/install")->assertRedirect();

    $cargo = Cargo::query()->where('slug', $slug)->firstOrFail();

    expect($cargo->config_stop)->toBe($stop);
    expect(in_array('eula', $cargo->features, true))->toBe($needsEula);
    expect($cargo->install_script)->toStartWith('#!/bin/bash');
    expect(json_decode($cargo->config_files, true))->toBeArray();
    expect(json_decode($cargo->config_startup, true))->toHaveKey('done');
})->with([
    'velocity' => ['minecraft-velocity', 'minecraft-velocity', 'shutdown', false],
    'bungeecord' => ['minecraft-bungeecord', 'minecraft-bungeecord', 'end', false],
    'fabric' => ['minecraft-fabric', 'minecraft-fabric', 'stop', true],
    'neoforge' => ['minecraft-neoforge', 'minecraft-neoforge', 'stop', true],
]);

/**
 * @return array<string, mixed>
 */
function depotItem(string $key): array
{
    return collect(config('depot.items'))->firstWhere('key', $key);
}

test('depot install scripts verify downloads against upstream checksums', function (string $key, array $expectedFragments) {
    $script = depotItem($key)['install_script'];

    foreach ($expectedFragments as $fragment) {
        expect($script)->toContain($fragment);
    }

    expect($script)->toMatch('/exit 1/');
})->with([
    'vanilla uses the mojang manifest sha1' => ['minecraft-vanilla', [
        ".downloads.server.sha1 // empty'",
        'sha1sum -c -',
    ]],
    'forge uses the maven sha1 sidecar' => ['minecraft-forge', [
        '"${INSTALLER_URL}.sha1"',
        'sha1sum -c -',
    ]],
    'neoforge verifies the installer and the adoptium jre' => ['minecraft-neoforge', [
        '"${INSTALLER_URL}.sha256"',
        '.[0].binary.package.checksum // empty',
        'echo "${JRE_SHA256}  /tmp/jre.tar.gz" | sha256sum -c -',
    ]],
    'paper uses the fill api sha256' => ['minecraft-paper', ['sha256sum -c -']],
    'velocity uses the fill api sha256' => ['minecraft-velocity', ['sha256sum -c -']],
]);

test('depot downloads without an upstream checksum are documented and fail closed', function (string $key) {
    $script = depotItem($key)['install_script'];

    expect($script)->toMatch('/no (published checksum|upstream hash)/')
        ->and($script)->toContain('curl -fsSL');
})->with(['minecraft-fabric', 'minecraft-bungeecord', 'game-rust', 'game-garrysmod', 'game-tf2']);

test('every depot download uses https with curl --fail', function () {
    foreach (config('depot.items') as $item) {
        $script = $item['install_script'];

        expect($script)->not->toContain('http://');

        preg_match_all('/\bcurl\s+(-\S+)/', $script, $matches);

        foreach ($matches[1] as $flags) {
            expect(str_contains($flags, 'f'))->toBeTrue("{$item['key']} has a curl call without --fail");
        }

        expect(str_contains($script, 'wget '))->toBeFalse("{$item['key']} uses wget");
    }
});
