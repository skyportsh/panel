<?php

use App\Models\User;
use App\Models\UserActivity;
use Illuminate\Auth\SessionGuard;
use Illuminate\Support\Facades\Auth;
use Illuminate\Support\Facades\DB;
use Inertia\Testing\AssertableInertia as Assert;

test('sessions page shows a safe empty state when session management is unsupported', function () {
    $user = User::factory()->create();

    config(['session.driver' => 'file']);

    $this->actingAs($user)
        ->get(route('sessions.edit'))
        ->assertOk()
        ->assertInertia(fn (Assert $page) => $page
            ->component('settings/sessions')
            ->where('canManageSessions', false)
            ->where(
                'sessionManagementNotice',
                'Session management is only available when the database session driver is enabled.',
            )
            ->has('sessions', 0));
});

test('sessions page lists database-backed sessions for the current user', function () {
    $user = User::factory()->create();

    config(['session.driver' => 'database']);

    DB::table('sessions')->insert([
        [
            'id' => 'session-current',
            'user_id' => $user->id,
            'ip_address' => '203.0.113.10',
            'user_agent' => 'Symfony',
            'payload' => 'payload',
            'last_activity' => now()->subMinute()->timestamp,
        ],
        [
            'id' => 'session-other',
            'user_id' => $user->id,
            'ip_address' => '203.0.113.11',
            'user_agent' => 'Firefox',
            'payload' => 'payload',
            'last_activity' => now()->subMinutes(5)->timestamp,
        ],
    ]);

    $this->actingAs($user)
        ->withSession(['_token' => 'token'])
        ->get(route('sessions.edit'))
        ->assertOk()
        ->assertInertia(fn (Assert $page) => $page
            ->component('settings/sessions')
            ->where('canManageSessions', true)
            ->where('sessionManagementNotice', null)
            ->has('sessions', 2));
});

test('session revocation is rejected when session management is unsupported', function () {
    $user = User::factory()->create();

    config(['session.driver' => 'file']);

    $this->actingAs($user)
        ->delete(route('sessions.destroy', 'session-other'))
        ->assertSessionHasErrors('session');
});

test('revoking another session deletes it, rotates remember_token, and forgets recaller cookie', function () {
    $user = User::factory()->create([
        'remember_token' => 'initial-remember-token',
    ]);

    config(['session.driver' => 'database']);

    DB::table('sessions')->insert([
        [
            'id' => 'session-current',
            'user_id' => $user->id,
            'ip_address' => '203.0.113.10',
            'user_agent' => 'Chrome',
            'payload' => 'payload',
            'last_activity' => now()->timestamp,
        ],
        [
            'id' => 'session-other',
            'user_id' => $user->id,
            'ip_address' => '203.0.113.11',
            'user_agent' => 'Firefox',
            'payload' => 'payload',
            'last_activity' => now()->subMinutes(5)->timestamp,
        ],
    ]);

    /** @var SessionGuard $guard */
    $guard = Auth::guard('web');
    $recallerName = $guard->getRecallerName();

    $response = $this->actingAs($user)
        ->withSession(['_token' => 'token'])
        ->from(route('sessions.edit'))
        ->delete(route('sessions.destroy', 'session-other'));

    $response
        ->assertSessionHasNoErrors()
        ->assertSessionHas('success', 'Session revoked.')
        ->assertRedirect(route('sessions.edit'))
        ->assertCookieExpired($recallerName);

    expect(DB::table('sessions')->where('id', 'session-other')->exists())->toBeFalse();
    expect(DB::table('sessions')->where('id', 'session-current')->exists())->toBeTrue();

    $user->refresh();
    expect($user->getRememberToken())
        ->not->toBe('initial-remember-token')
        ->and(strlen((string) $user->getRememberToken()))->toBe(60);
});

test('revoked device cannot re-authenticate using its previous recaller cookie', function () {
    $user = User::factory()->create([
        'remember_token' => 'stale-remember-token',
    ]);

    config(['session.driver' => 'database']);

    DB::table('sessions')->insert([
        'id' => 'session-stolen',
        'user_id' => $user->id,
        'ip_address' => '198.51.100.42',
        'user_agent' => 'Safari',
        'payload' => 'payload',
        'last_activity' => now()->subMinute()->timestamp,
    ]);

    /** @var SessionGuard $guard */
    $guard = Auth::guard('web');
    $recallerName = $guard->getRecallerName();
    $oldRecallerValue = $user->getAuthIdentifier()
        .'|stale-remember-token|'
        .$guard->hashPasswordForCookie($user->getAuthPassword());

    $this->actingAs($user)
        ->withSession(['_token' => 'token'])
        ->delete(route('sessions.destroy', 'session-stolen'))
        ->assertSessionHasNoErrors();

    $rotatedToken = $user->refresh()->getRememberToken();
    expect($rotatedToken)->not->toBe('stale-remember-token');

    Auth::guard('web')->logoutCurrentDevice();
    Auth::forgetGuards();
    $this->flushSession();

    $this->withCookie($recallerName, $oldRecallerValue)
        ->get(route('profile.edit'))
        ->assertRedirect(route('login'));

    $this->assertGuest();

    Auth::forgetGuards();
    $this->flushSession();

    $newRecallerValue = $user->getAuthIdentifier()
        .'|'.$rotatedToken.'|'
        .$guard->hashPasswordForCookie($user->getAuthPassword());

    $this->withCookie($recallerName, $newRecallerValue)
        ->get(route('profile.edit'))
        ->assertOk();

    $this->assertAuthenticatedAs($user);
});

test('revoking a nonexistent or other user session fails without rotating remember_token', function () {
    $user = User::factory()->create([
        'remember_token' => 'unchanged-token',
    ]);
    $otherUser = User::factory()->create();

    config(['session.driver' => 'database']);

    DB::table('sessions')->insert([
        'id' => 'other-user-session',
        'user_id' => $otherUser->id,
        'ip_address' => '203.0.113.99',
        'user_agent' => 'Firefox',
        'payload' => 'payload',
        'last_activity' => now()->timestamp,
    ]);

    $this->actingAs($user)
        ->withSession(['_token' => 'token'])
        ->from(route('sessions.edit'))
        ->delete(route('sessions.destroy', 'other-user-session'))
        ->assertSessionHasErrors('session')
        ->assertRedirect(route('sessions.edit'));

    expect(DB::table('sessions')->where('id', 'other-user-session')->exists())->toBeTrue();
    expect($user->refresh()->getRememberToken())->toBe('unchanged-token');
});

test('revoking the current session is rejected', function () {
    $user = User::factory()->create([
        'remember_token' => 'unchanged-current-token',
    ]);

    config(['session.driver' => 'database']);

    $this->actingAs($user)
        ->get(route('sessions.edit'))
        ->assertOk();

    $currentSessionId = session()->getId();

    $this->withCookie(config('session.cookie'), $currentSessionId)
        ->from(route('sessions.edit'))
        ->delete(route('sessions.destroy', $currentSessionId))
        ->assertSessionHasErrors('session')
        ->assertRedirect(route('sessions.edit'));

    expect(DB::table('sessions')->where('id', $currentSessionId)->exists())->toBeTrue();
    expect($user->refresh()->getRememberToken())->toBe('unchanged-current-token');
});

test('revoking all other sessions removes every other session and rotates remember_token', function () {
    $user = User::factory()->create([
        'remember_token' => 'bulk-old-token',
    ]);
    $otherUser = User::factory()->create();

    config(['session.driver' => 'database']);

    $this->actingAs($user)
        ->get(route('sessions.edit'))
        ->assertOk();

    $currentSessionId = session()->getId();

    DB::table('sessions')->insert([
        [
            'id' => 'session-other-1',
            'user_id' => $user->id,
            'ip_address' => '203.0.113.11',
            'user_agent' => 'Firefox',
            'payload' => 'payload',
            'last_activity' => now()->subMinutes(5)->timestamp,
        ],
        [
            'id' => 'session-other-2',
            'user_id' => $user->id,
            'ip_address' => '203.0.113.12',
            'user_agent' => 'Safari',
            'payload' => 'payload',
            'last_activity' => now()->subMinutes(10)->timestamp,
        ],
        [
            'id' => 'session-foreign-user',
            'user_id' => $otherUser->id,
            'ip_address' => '203.0.113.13',
            'user_agent' => 'Edge',
            'payload' => 'payload',
            'last_activity' => now()->subMinutes(2)->timestamp,
        ],
    ]);

    /** @var SessionGuard $guard */
    $guard = Auth::guard('web');

    $this->withCookie(config('session.cookie'), $currentSessionId)
        ->from(route('sessions.edit'))
        ->delete(route('sessions.destroy-others'))
        ->assertSessionHasNoErrors()
        ->assertSessionHas('success', 'All other sessions revoked.')
        ->assertRedirect(route('sessions.edit'))
        ->assertCookieExpired($guard->getRecallerName());

    expect(DB::table('sessions')->where('id', $currentSessionId)->exists())->toBeTrue();
    expect(DB::table('sessions')->where('id', 'session-other-1')->exists())->toBeFalse();
    expect(DB::table('sessions')->where('id', 'session-other-2')->exists())->toBeFalse();
    expect(DB::table('sessions')->where('id', 'session-foreign-user')->exists())->toBeTrue();
    expect($user->refresh()->getRememberToken())->not->toBe('bulk-old-token');
});

test('revoking all other sessions still rotates remember_token when no other session rows exist', function () {
    $user = User::factory()->create([
        'remember_token' => 'expired-session-recaller-token',
    ]);

    config(['session.driver' => 'database']);

    $this->actingAs($user)
        ->withSession(['_token' => 'token'])
        ->from(route('sessions.edit'))
        ->delete(route('sessions.destroy-others'))
        ->assertSessionHasNoErrors()
        ->assertSessionHas('success', 'All other sessions revoked.');

    expect($user->refresh()->getRememberToken())->not->toBe('expired-session-recaller-token');
});

test('session management and revocation are disabled while impersonating another user', function () {
    $admin = User::factory()->create(['is_admin' => true]);
    $target = User::factory()->create([
        'remember_token' => 'target-remember-token',
    ]);

    config(['session.driver' => 'database']);

    DB::table('sessions')->insert([
        'id' => 'target-active-session',
        'user_id' => $target->id,
        'ip_address' => '203.0.113.55',
        'user_agent' => 'Chrome',
        'payload' => 'payload',
        'last_activity' => now()->timestamp,
    ]);

    $this->actingAs($target)
        ->withSession(['impersonator_id' => $admin->id])
        ->get(route('sessions.edit'))
        ->assertOk()
        ->assertInertia(fn (Assert $page) => $page
            ->component('settings/sessions')
            ->where('canManageSessions', false)
            ->where(
                'sessionManagementNotice',
                'Session management is disabled while impersonating another user.',
            )
            ->has('sessions', 0));

    $this->actingAs($target)
        ->withSession(['impersonator_id' => $admin->id])
        ->from(route('sessions.edit'))
        ->delete(route('sessions.destroy', 'target-active-session'))
        ->assertSessionHasErrors('session');

    $this->actingAs($target)
        ->withSession(['impersonator_id' => $admin->id])
        ->from(route('sessions.edit'))
        ->delete(route('sessions.destroy-others'))
        ->assertSessionHasErrors('session');

    expect(DB::table('sessions')->where('id', 'target-active-session')->exists())->toBeTrue();
    expect($target->refresh()->getRememberToken())->toBe('target-remember-token');
});

test('expired database sessions are excluded from active sessions list', function () {
    $user = User::factory()->create();

    config([
        'session.driver' => 'database',
        'session.lifetime' => 120,
    ]);

    DB::table('sessions')->insert([
        [
            'id' => 'session-active',
            'user_id' => $user->id,
            'ip_address' => '203.0.113.10',
            'user_agent' => 'Chrome',
            'payload' => 'payload',
            'last_activity' => now()->subMinutes(10)->timestamp,
        ],
        [
            'id' => 'session-expired',
            'user_id' => $user->id,
            'ip_address' => '203.0.113.11',
            'user_agent' => 'Firefox',
            'payload' => 'payload',
            'last_activity' => now()->subMinutes(125)->timestamp,
        ],
    ]);

    $this->actingAs($user)
        ->withSession(['_token' => 'token'])
        ->get(route('sessions.edit'))
        ->assertOk()
        ->assertInertia(fn (Assert $page) => $page
            ->component('settings/sessions')
            ->has('sessions', 1)
            ->where('sessions.0.id', 'session-active'));
});

test('activity log redacts session ids when revoking a session', function () {
    $user = User::factory()->create();

    config(['session.driver' => 'database']);

    DB::table('sessions')->insert([
        'id' => 'secret-session-token-123',
        'user_id' => $user->id,
        'ip_address' => '203.0.113.10',
        'user_agent' => 'Chrome',
        'payload' => 'payload',
        'last_activity' => now()->timestamp,
    ]);

    $this->actingAs($user)
        ->withSession(['_token' => 'token'])
        ->delete(route('sessions.destroy', 'secret-session-token-123'))
        ->assertSessionHasNoErrors();

    $activity = UserActivity::query()->whereBelongsTo($user)->latest()->first();

    expect($activity)->not->toBeNull();
    expect($activity?->action)->toBe('Revoked session');
    expect($activity?->path)->toBe('/settings/sessions/[redacted]');
    expect($activity?->context['route_parameters'] ?? [])->not->toHaveKey('session');
    expect((string) ($activity?->context['full_url'] ?? ''))->not->toContain('secret-session-token-123');
});
