<?php

use App\Models\User;
use App\Models\UserActivity;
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
