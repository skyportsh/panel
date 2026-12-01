<?php

use App\Models\Allocation;
use App\Models\ApiKey;
use App\Models\Cargo;
use App\Models\Location;
use App\Models\Node;
use App\Models\Server;
use App\Models\User;
use Inertia\Testing\AssertableInertia as Assert;

test('authenticated user can view, create, update, and delete personal client api keys', function () {
    $user = User::factory()->create();
    $location = Location::factory()->create();
    $node = Node::factory()->create(['location_id' => $location->id]);
    $cargo = Cargo::factory()->create();
    $allocation = Allocation::factory()->create(['node_id' => $node->id]);
    $ownedServer = Server::factory()->create([
        'user_id' => $user->id,
        'node_id' => $node->id,
        'cargo_id' => $cargo->id,
        'allocation_id' => $allocation->id,
    ]);
    $foreignServer = Server::factory()->create([
        'user_id' => User::factory()->create()->id,
        'node_id' => $node->id,
        'cargo_id' => $cargo->id,
        'allocation_id' => Allocation::factory()->create(['node_id' => $node->id])->id,
    ]);

    $this->withSession(['auth.password_confirmed_at' => time()]);

    $this->actingAs($user)
        ->get(route('api-keys.index'))
        ->assertOk()
        ->assertInertia(fn (Assert $page) => $page
            ->component('settings/api-keys')
            ->has('permissionGroups')
            ->has('accessibleServers', 1));

    // Rejects scoping to a server the user cannot access.
    $this->actingAs($user)
        ->post(route('api-keys.store'), [
            'name' => 'Forbidden Scope',
            'permissions' => ['server.read'],
            'allowed_servers' => [$foreignServer->id],
        ])
        ->assertSessionHasErrors('allowed_servers');

    $storeResponse = $this->actingAs($user)
        ->post(route('api-keys.store'), [
            'name' => 'Deploy Bot',
            'permissions' => ['server.read', 'backup.create'],
            'allowed_ips' => '203.0.113.0/24',
            'allowed_servers' => [$ownedServer->id],
            'rate_limit' => 90,
        ])
        ->assertRedirect();

    $token = $storeResponse->getSession()->get('new_api_key_token');
    expect($token)->toBeString()->toStartWith('skp_c_');

    $key = ApiKey::query()->where('user_id', $user->id)->firstOrFail();

    expect($key->type)->toBe(ApiKey::TYPE_CLIENT)
        ->and($key->permissions)->toBe(['server.read', 'backup.create'])
        ->and($key->allowed_ips)->toBe(['203.0.113.0/24'])
        ->and($key->allowed_servers)->toBe([$ownedServer->id])
        ->and($key->rate_limit)->toBe(90);

    // Update name and revoke flag.
    $this->actingAs($user)
        ->patch(route('api-keys.update', $key), [
            'name' => 'Deploy Bot Renamed',
            'revoked' => true,
        ])
        ->assertRedirect();

    $key->refresh();
    expect($key->name)->toBe('Deploy Bot Renamed')
        ->and($key->isRevoked())->toBeTrue();

    // Non-owner cannot modify or delete another user's key (404 avoids existence disclosure).
    $otherUser = User::factory()->create();
    $this->actingAs($otherUser)
        ->delete(route('api-keys.destroy', $key))
        ->assertNotFound();

    $this->actingAs($user)
        ->delete(route('api-keys.destroy', $key))
        ->assertRedirect();

    expect(ApiKey::query()->find($key->id))->toBeNull();
});

test('creating or updating a client api key requires a recent password confirmation', function () {
    $user = User::factory()->create();
    $key = ApiKey::factory()->create([
        'user_id' => $user->id,
        'type' => ApiKey::TYPE_CLIENT,
        'name' => 'Original',
    ]);

    $this->actingAs($user)
        ->from(route('api-keys.index'))
        ->post(route('api-keys.store'), [
            'name' => 'Hijacker Key',
            'permissions' => ['account.read'],
        ])
        ->assertRedirect(route('password.confirm'));

    $this->actingAs($user)
        ->patchJson(route('api-keys.update', $key), ['name' => 'Renamed'])
        ->assertStatus(423);

    expect(ApiKey::query()->where('user_id', $user->id)->count())->toBe(1)
        ->and($key->fresh()->name)->toBe('Original');
});

test('client api keys cannot be created or updated while impersonating', function () {
    $admin = User::factory()->create(['is_admin' => true]);
    $user = User::factory()->create();
    $key = ApiKey::factory()->create([
        'user_id' => $user->id,
        'type' => ApiKey::TYPE_CLIENT,
        'name' => 'Original',
    ]);

    $this->actingAs($user)
        ->withSession([
            'impersonator_id' => $admin->id,
            'auth.password_confirmed_at' => time(),
        ])
        ->from(route('api-keys.index'))
        ->post(route('api-keys.store'), [
            'name' => 'Admin Minted',
            'permissions' => ['account.read'],
        ])
        ->assertRedirect(route('api-keys.index'))
        ->assertSessionHasErrors('api_key');

    $this->actingAs($user)
        ->from(route('api-keys.index'))
        ->patch(route('api-keys.update', $key), ['name' => 'Renamed', 'revoked' => false])
        ->assertSessionHasErrors('api_key');

    expect(ApiKey::query()->where('user_id', $user->id)->count())->toBe(1)
        ->and($key->fresh()->name)->toBe('Original');
});
