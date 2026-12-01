<?php

use App\Models\ApiKey;
use App\Models\Passkey;
use App\Models\User;
use App\Services\Api\ApiKeyService;
use Illuminate\Auth\Notifications\ResetPassword;
use Illuminate\Support\Facades\Cache;
use Illuminate\Support\Facades\DB;
use Illuminate\Support\Facades\Notification;
use Laravel\Fortify\Features;

beforeEach(function () {
    $this->skipUnlessFortifyFeature(Features::resetPasswords());
});

test('reset password link screen can be rendered', function () {
    $response = $this->get(route('password.request'));

    $response->assertOk();
});

test('reset password link can be requested', function () {
    Notification::fake();

    $user = User::factory()->create();

    $this->post(route('password.email'), ['email' => $user->email]);

    Notification::assertSentTo($user, ResetPassword::class);
});

test('reset password screen can be rendered', function () {
    Notification::fake();

    $user = User::factory()->create();

    $this->post(route('password.email'), ['email' => $user->email]);

    Notification::assertSentTo($user, ResetPassword::class, function ($notification) {
        $response = $this->get(route('password.reset', $notification->token));

        $response->assertOk();

        return true;
    });
});

test('password can be reset with valid token', function () {
    Notification::fake();

    $user = User::factory()->create();

    $this->post(route('password.email'), ['email' => $user->email]);

    Notification::assertSentTo($user, ResetPassword::class, function ($notification) use ($user) {
        $response = $this->post(route('password.update'), [
            'token' => $notification->token,
            'email' => $user->email,
            'password' => 'StrongPass123!',
            'password_confirmation' => 'StrongPass123!',
        ]);

        $response
            ->assertSessionHasNoErrors()
            ->assertRedirect(route('login'));

        return true;
    });
});

test('resetting the password revokes every session and remember token', function () {
    Notification::fake();

    config(['session.driver' => 'database']);

    $user = User::factory()->create(['remember_token' => 'old-remember-token']);

    DB::table('sessions')->insert([
        'id' => 'stolen-session', 'user_id' => $user->id, 'ip_address' => '198.51.100.9', 'user_agent' => 'Attacker', 'payload' => 'payload', 'last_activity' => now()->timestamp,
    ]);

    $this->post(route('password.email'), ['email' => $user->email]);

    Notification::assertSentTo($user, ResetPassword::class, function ($notification) use ($user) {
        $this->post(route('password.update'), [
            'token' => $notification->token,
            'email' => $user->email,
            'password' => 'StrongPass123!',
            'password_confirmation' => 'StrongPass123!',
        ])->assertSessionHasNoErrors();

        return true;
    });

    expect(DB::table('sessions')->where('user_id', $user->id)->exists())->toBeFalse()
        ->and($user->refresh()->getRememberToken())->not->toBe('old-remember-token');
});

test('resetting the password revokes registered passkeys and flushes api key auth cache', function () {
    Notification::fake();

    $user = User::factory()->create();
    $otherUser = User::factory()->create();

    Passkey::factory()->for($user)->create();
    $otherPasskey = Passkey::factory()->for($otherUser)->create();

    $createdKey = app(ApiKeyService::class)->create($user, ApiKey::TYPE_CLIENT, [
        'name' => 'Account Key',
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

    $this->post(route('password.email'), ['email' => $user->email]);

    Notification::assertSentTo($user, ResetPassword::class, function ($notification) use ($user) {
        $this->post(route('password.update'), [
            'token' => $notification->token,
            'email' => $user->email,
            'password' => 'StrongPass123!',
            'password_confirmation' => 'StrongPass123!',
        ])->assertSessionHasNoErrors();

        return true;
    });

    expect($user->fresh()->passkeys()->count())->toBe(0)
        ->and($otherUser->fresh()->passkeys()->whereKey($otherPasskey->id)->exists())->toBeTrue()
        ->and(Cache::get($verifiedCacheKey))->toBeNull();
});

test('password cannot be reset with invalid token', function () {
    $user = User::factory()->create();

    $response = $this->post(route('password.update'), [
        'token' => 'invalid-token',
        'email' => $user->email,
        'password' => 'StrongPass123!',
        'password_confirmation' => 'StrongPass123!',
    ]);

    $response->assertSessionHasErrors('email');
});
