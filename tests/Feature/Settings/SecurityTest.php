<?php

use App\Models\ApiKey;
use App\Models\Passkey;
use App\Models\User;
use App\Models\UserActivity;
use App\Services\Api\ApiKeyService;
use Illuminate\Auth\SessionGuard;
use Illuminate\Support\Facades\Auth;
use Illuminate\Support\Facades\Cache;
use Illuminate\Support\Facades\DB;
use Illuminate\Support\Facades\Hash;
use Inertia\Testing\AssertableInertia as Assert;
use Laravel\Fortify\Features;

test('security page is displayed', function () {
    $this->skipUnlessFortifyFeature(Features::twoFactorAuthentication());

    Features::twoFactorAuthentication([
        'confirm' => true,
        'confirmPassword' => true,
    ]);

    $user = User::factory()->create();

    $this->actingAs($user)
        ->get(route('security.edit'))
        ->assertOk()
        ->assertInertia(fn (Assert $page) => $page
            ->component('settings/security')
            ->where('canManageTwoFactor', true)
            ->where('twoFactorEnabled', false),
        );
});

test('security page does not require password confirmation', function () {
    $this->skipUnlessFortifyFeature(Features::twoFactorAuthentication());

    $user = User::factory()->create();

    Features::twoFactorAuthentication([
        'confirm' => true,
        'confirmPassword' => true,
    ]);

    // The security page should not require password confirmation even when
    // confirmPassword is enabled. The password.confirm middleware was removed
    // from the view action because it caused 405 errors on mobile browsers.
    $this->actingAs($user)
        ->get(route('security.edit'))
        ->assertOk()
        ->assertInertia(fn (Assert $page) => $page
            ->component('settings/security'),
        );
});

test('security page renders without two factor when feature is disabled', function () {
    $this->skipUnlessFortifyFeature(Features::twoFactorAuthentication());

    config(['fortify.features' => []]);

    $user = User::factory()->create();

    $this->actingAs($user)
        ->get(route('security.edit'))
        ->assertOk()
        ->assertInertia(fn (Assert $page) => $page
            ->component('settings/security')
            ->where('canManageTwoFactor', false)
            ->missing('twoFactorEnabled')
            ->missing('requiresConfirmation'),
        );
});

test('password can be updated', function () {
    $user = User::factory()->create();

    $response = $this
        ->actingAs($user)
        ->from(route('security.edit'))
        ->put(route('user-password.update'), [
            'current_password' => 'password',
            'password' => 'StrongPass123!',
            'password_confirmation' => 'StrongPass123!',
        ]);

    $response
        ->assertSessionHasNoErrors()
        ->assertRedirect(route('security.edit'));

    expect(Hash::check('StrongPass123!', $user->refresh()->password))->toBeTrue();
});

test('correct password must be provided to update password', function () {
    $user = User::factory()->create();

    $response = $this
        ->actingAs($user)
        ->from(route('security.edit'))
        ->put(route('user-password.update'), [
            'current_password' => 'wrong-password',
            'password' => 'StrongPass123!',
            'password_confirmation' => 'StrongPass123!',
        ]);

    $response
        ->assertSessionHasErrors('current_password')
        ->assertRedirect(route('security.edit'));
});

test('password can be updated via form method spoofing and records activity', function () {
    $user = User::factory()->create();

    $response = $this
        ->actingAs($user)
        ->from(route('security.edit'))
        ->post(route('user-password.update', ['_method' => 'PUT']), [
            'current_password' => 'password',
            'password' => 'StrongPass123!',
            'password_confirmation' => 'StrongPass123!',
        ]);

    $response
        ->assertSessionHasNoErrors()
        ->assertRedirect(route('security.edit'));

    expect(Hash::check('StrongPass123!', $user->refresh()->password))->toBeTrue();

    $activity = UserActivity::query()->whereBelongsTo($user)->latest()->first();

    expect($activity)->not->toBeNull();
    expect($activity?->action)->toBe('Changed password');
    expect($activity?->route_name)->toBe('user-password.update');
});

test('method not allowed on security view route renders inertia 405 error page', function () {
    $user = User::factory()->create();

    $this->actingAs($user)
        ->put(route('security.edit'))
        ->assertMethodNotAllowed()
        ->assertHeader('Allow', 'GET, HEAD')
        ->assertInertia(fn (Assert $page) => $page
            ->component('errors/error')
            ->where('status', 405)
            ->where('method', 'PUT'));
});

test('changing the password revokes other sessions and remember tokens but keeps the current session', function () {
    $user = User::factory()->create(['remember_token' => 'old-remember-token']);
    $otherUser = User::factory()->create();

    config(['session.driver' => 'database']);

    $this->actingAs($user)->get(route('security.edit'))->assertOk();

    $currentSessionId = session()->getId();

    DB::table('sessions')->insert([
        ['id' => 'stolen-session', 'user_id' => $user->id, 'ip_address' => '198.51.100.9', 'user_agent' => 'Attacker', 'payload' => 'payload', 'last_activity' => now()->timestamp],
        ['id' => 'foreign-session', 'user_id' => $otherUser->id, 'ip_address' => '203.0.113.2', 'user_agent' => 'Other', 'payload' => 'payload', 'last_activity' => now()->timestamp],
    ]);

    /** @var SessionGuard $guard */
    $guard = Auth::guard('web');

    $this->withCookie(config('session.cookie'), $currentSessionId)
        ->from(route('security.edit'))
        ->put(route('user-password.update'), [
            'current_password' => 'password',
            'password' => 'StrongPass123!',
            'password_confirmation' => 'StrongPass123!',
        ])
        ->assertSessionHasNoErrors()
        ->assertCookieExpired($guard->getRecallerName());

    expect(DB::table('sessions')->where('id', $currentSessionId)->exists())->toBeTrue()
        ->and(DB::table('sessions')->where('id', 'stolen-session')->exists())->toBeFalse()
        ->and(DB::table('sessions')->where('id', 'foreign-session')->exists())->toBeTrue()
        ->and($user->refresh()->getRememberToken())->not->toBe('old-remember-token');
});

test('changing the password flushes cached api key auth entries while preserving registered passkeys', function () {
    $user = User::factory()->create();
    $passkey = Passkey::factory()->for($user)->create();

    $createdKey = app(ApiKeyService::class)->create($user, ApiKey::TYPE_CLIENT, [
        'name' => 'Cached Client Key',
        'permissions' => ['account.read'],
    ]);

    $this->withToken($createdKey['plainTextToken'])
        ->getJson('/api/v1/client/account')
        ->assertOk();

    $verifiedCacheKey = ApiKeyService::verifiedCacheKey(
        $createdKey['apiKey']->type,
        $createdKey['apiKey']->identifier,
        $createdKey['apiKey']->token_hash,
    );

    expect(Cache::get($verifiedCacheKey))->toBeArray();

    $this->actingAs($user)
        ->from(route('security.edit'))
        ->put(route('user-password.update'), [
            'current_password' => 'password',
            'password' => 'StrongPass123!',
            'password_confirmation' => 'StrongPass123!',
        ])
        ->assertSessionHasNoErrors()
        ->assertRedirect(route('security.edit'));

    expect(Cache::get($verifiedCacheKey))->toBeNull()
        ->and($user->fresh()->passkeys()->whereKey($passkey->id)->exists())->toBeTrue();
});
