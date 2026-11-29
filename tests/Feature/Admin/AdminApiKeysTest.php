<?php

use App\Models\ApiKey;
use App\Models\User;
use App\Services\Api\ApiKeyService;
use Inertia\Testing\AssertableInertia as Assert;

test('non-admin users cannot access admin api keys management', function () {
    $user = User::factory()->create(['is_admin' => false]);

    $this->actingAs($user)->get(route('admin.api-keys.index'))->assertForbidden();
    $this->actingAs($user)->post(route('admin.api-keys.store'), [])->assertForbidden();
});

test('admin can list, create, update, revoke, and delete application api keys', function () {
    $admin = User::factory()->create(['is_admin' => true]);
    $user = User::factory()->create();

    app(ApiKeyService::class)->create($user, ApiKey::TYPE_CLIENT, [
        'name' => 'Existing Client Key',
        'permissions' => ['server.read'],
    ]);

    $this->actingAs($admin)
        ->get(route('admin.api-keys.index'))
        ->assertOk()
        ->assertInertia(fn (Assert $page) => $page
            ->component('admin/api-keys')
            ->has('apiKeys.data', 1)
            ->has('permissionGroups')
            ->has('clientPermissionGroups'));

    $storeResponse = $this->actingAs($admin)
        ->post(route('admin.api-keys.store'), [
            'name' => 'Billing Provisioner',
            'permissions' => ['admin.users.*', 'admin.servers.create'],
            'allowed_ips' => ['10.0.0.0/8'],
            'rate_limit' => 500,
        ])
        ->assertRedirect();

    $token = $storeResponse->getSession()->get('new_admin_api_key_token');
    expect($token)->toBeString()->toStartWith('skp_a_');

    $appKey = ApiKey::query()->where('type', ApiKey::TYPE_APPLICATION)->firstOrFail();

    $this->actingAs($admin)
        ->patch(route('admin.api-keys.update', $appKey), [
            'revoked' => true,
        ])
        ->assertRedirect();

    expect($appKey->fresh()->isRevoked())->toBeTrue();

    $this->actingAs($admin)
        ->delete(route('admin.api-keys.destroy', $appKey))
        ->assertRedirect();

    expect(ApiKey::query()->find($appKey->id))->toBeNull();
});
