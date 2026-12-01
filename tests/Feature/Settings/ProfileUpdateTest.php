<?php

use App\Models\Allocation;
use App\Models\Cargo;
use App\Models\Node;
use App\Models\NodeCredential;
use App\Models\Server;
use App\Models\User;
use App\Models\UserActivity;
use Illuminate\Support\Facades\DB;
use Illuminate\Support\Facades\Hash;
use Illuminate\Support\Facades\Http;
use Illuminate\Support\Facades\Password;

test('profile page is displayed', function () {
    $user = User::factory()->create();

    $response = $this
        ->actingAs($user)
        ->get(route('profile.edit'));

    $response->assertOk();
});

test('profile name can be updated without password confirmation when email is unchanged', function () {
    $user = User::factory()->create();
    $originalVerifiedAt = $user->email_verified_at;

    $response = $this
        ->actingAs($user)
        ->patch(route('profile.update'), [
            'name' => 'Test User',
            'email' => $user->email,
        ]);

    $response
        ->assertSessionHasNoErrors()
        ->assertRedirect(route('profile.edit'));

    $user->refresh();

    expect($user->name)->toBe('Test User');
    expect($user->email_verified_at?->toIso8601String())
        ->toBe($originalVerifiedAt?->toIso8601String());
});

test('email change requires current password confirmation', function () {
    $user = User::factory()->create();
    $originalEmail = $user->email;

    $response = $this
        ->actingAs($user)
        ->from(route('profile.edit'))
        ->patch(route('profile.update'), [
            'name' => 'Test User',
            'email' => 'new@example.com',
        ]);

    $response
        ->assertSessionHasErrors('current_password')
        ->assertRedirect(route('profile.edit'));

    expect($user->refresh()->email)->toBe($originalEmail);
});

test('email change is rejected when current password is incorrect', function () {
    $user = User::factory()->create();
    $originalEmail = $user->email;

    $response = $this
        ->actingAs($user)
        ->from(route('profile.edit'))
        ->patch(route('profile.update'), [
            'name' => 'Test User',
            'email' => 'new@example.com',
            'current_password' => 'wrong-password',
        ]);

    $response
        ->assertSessionHasErrors('current_password')
        ->assertRedirect(route('profile.edit'));

    expect($user->refresh()->email)->toBe($originalEmail);
});

test('profile information and email can be updated with valid current password', function () {
    $user = User::factory()->create();

    $response = $this
        ->actingAs($user)
        ->patch(route('profile.update'), [
            'name' => 'Test User',
            'email' => 'test@example.com',
            'current_password' => 'password',
        ]);

    $response
        ->assertSessionHasNoErrors()
        ->assertRedirect(route('profile.edit'));

    $user->refresh();

    expect($user->name)->toBe('Test User');
    expect($user->email)->toBe('test@example.com');
    expect($user->email_verified_at)->toBeNull();
});

test('case-only email normalization does not require password confirmation, stores lowercase, and preserves verification', function () {
    $user = User::factory()->create(['email' => 'caseuser@example.com']);
    $originalVerifiedAt = $user->email_verified_at;

    $response = $this
        ->actingAs($user)
        ->patch(route('profile.update'), [
            'name' => $user->name,
            'email' => '  CASEUSER@EXAMPLE.COM  ',
        ]);

    $response
        ->assertSessionHasNoErrors()
        ->assertRedirect(route('profile.edit'));

    $user->refresh();

    expect($user->email)->toBe('caseuser@example.com');
    expect($user->email_verified_at?->toIso8601String())
        ->toBe($originalVerifiedAt?->toIso8601String());
});

test('profile update is rate limited to prevent password brute forcing', function () {
    $user = User::factory()->create();

    for ($i = 0; $i < 6; $i++) {
        $this->actingAs($user)
            ->from(route('profile.edit'))
            ->patch(route('profile.update'), [
                'name' => $user->name,
                'email' => 'attacker@example.com',
                'current_password' => 'wrong-password',
            ])
            ->assertSessionHasErrors('current_password');
    }

    $this->actingAs($user)
        ->from(route('profile.edit'))
        ->patch(route('profile.update'), [
            'name' => $user->name,
            'email' => 'attacker@example.com',
            'current_password' => 'password',
        ])
        ->assertTooManyRequests();
});

test('user can delete their account', function () {
    $user = User::factory()->create();

    $response = $this
        ->actingAs($user)
        ->delete(route('profile.destroy'), [
            'password' => 'password',
        ]);

    $response
        ->assertSessionHasNoErrors()
        ->assertRedirect('/');

    $this->assertGuest();
    expect($user->fresh())->toBeNull();
    expect(UserActivity::query()->count())->toBe(0);
});

test('deleting an account does not record activity for a deleted user', function () {
    $user = User::factory()->create();

    $this
        ->actingAs($user)
        ->delete(route('profile.destroy'), [
            'password' => 'password',
        ])
        ->assertSessionHasNoErrors()
        ->assertRedirect('/');

    expect($user->activities()->count())->toBe(0);
});

test('correct password must be provided to delete account', function () {
    $user = User::factory()->create();

    $response = $this
        ->actingAs($user)
        ->from(route('profile.edit'))
        ->delete(route('profile.destroy'), [
            'password' => 'wrong-password',
        ]);

    $response
        ->assertSessionHasErrors('password')
        ->assertRedirect(route('profile.edit'));

    expect($user->fresh())->not->toBeNull();
});

test('deleting an account notifies skyportd to remove owned servers and frees allocations', function () {
    Http::fake([
        'http://node.example.com:2800/api/daemon/servers/*' => Http::response([
            'ok' => true,
        ]),
    ]);

    $user = User::factory()->create();
    $otherUser = User::factory()->create();

    $node = Node::factory()->create([
        'daemon_uuid' => '550e8400-e29b-41d4-a716-446655440010',
        'daemon_port' => 2800,
        'fqdn' => 'node.example.com',
        'use_ssl' => false,
    ]);
    NodeCredential::factory()->create([
        'daemon_callback_token' => 'callback-token',
        'node_id' => $node->id,
    ]);
    $cargo = Cargo::factory()->create();

    $allocationOne = Allocation::factory()->create(['node_id' => $node->id]);
    $allocationTwo = Allocation::factory()->create(['node_id' => $node->id]);
    $otherAllocation = Allocation::factory()->create(['node_id' => $node->id]);

    $serverOne = Server::factory()->create([
        'cargo_id' => $cargo->id,
        'allocation_id' => $allocationOne->id,
        'node_id' => $node->id,
        'user_id' => $user->id,
    ]);
    $serverTwo = Server::factory()->create([
        'cargo_id' => $cargo->id,
        'allocation_id' => $allocationTwo->id,
        'node_id' => $node->id,
        'user_id' => $user->id,
    ]);
    $otherServer = Server::factory()->create([
        'cargo_id' => $cargo->id,
        'allocation_id' => $otherAllocation->id,
        'node_id' => $node->id,
        'user_id' => $otherUser->id,
    ]);

    $allocationOne->update(['server_id' => $serverOne->id]);
    $allocationTwo->update(['server_id' => $serverTwo->id]);
    $otherAllocation->update(['server_id' => $otherServer->id]);

    $this
        ->actingAs($user)
        ->delete(route('profile.destroy'), [
            'password' => 'password',
        ])
        ->assertSessionHasNoErrors()
        ->assertRedirect('/');

    $this->assertGuest();
    expect($user->fresh())->toBeNull();
    expect(Server::find($serverOne->id))->toBeNull();
    expect(Server::find($serverTwo->id))->toBeNull();
    expect(Server::find($otherServer->id))->not->toBeNull();
    expect($allocationOne->fresh()->server_id)->toBeNull();
    expect($allocationTwo->fresh()->server_id)->toBeNull();
    expect($otherAllocation->fresh()->server_id)->toBe($otherServer->id);

    Http::assertSentCount(2);
    foreach ([$serverOne, $serverTwo] as $ownedServer) {
        Http::assertSent(function ($request) use ($ownedServer) {
            return $request->method() === 'DELETE'
                && $request->url() === "http://node.example.com:2800/api/daemon/servers/{$ownedServer->id}"
                && $request->hasHeader('Authorization', 'Bearer callback-token')
                && $request['uuid'] === '550e8400-e29b-41d4-a716-446655440010';
        });
    }
});

test('deleting an account still succeeds and frees allocations when skyportd is unreachable', function () {
    Http::fake([
        'http://node.example.com:2800/api/daemon/servers/*' => Http::response([
            'message' => 'daemon unavailable',
        ], 500),
    ]);

    $user = User::factory()->create();
    $node = Node::factory()->create([
        'daemon_uuid' => '550e8400-e29b-41d4-a716-446655440011',
        'daemon_port' => 2800,
        'fqdn' => 'node.example.com',
        'use_ssl' => false,
    ]);
    NodeCredential::factory()->create([
        'daemon_callback_token' => 'callback-token',
        'node_id' => $node->id,
    ]);
    $cargo = Cargo::factory()->create();
    $allocation = Allocation::factory()->create(['node_id' => $node->id]);
    $server = Server::factory()->create([
        'cargo_id' => $cargo->id,
        'allocation_id' => $allocation->id,
        'node_id' => $node->id,
        'user_id' => $user->id,
    ]);
    $allocation->update(['server_id' => $server->id]);

    $this
        ->actingAs($user)
        ->delete(route('profile.destroy'), [
            'password' => 'password',
        ])
        ->assertSessionHasNoErrors()
        ->assertRedirect('/');

    $this->assertGuest();
    expect($user->fresh())->toBeNull();
    expect(Server::find($server->id))->toBeNull();
    expect($allocation->fresh()->server_id)->toBeNull();
    Http::assertSentCount(1);
});

test('changing the email revokes other sessions and remember tokens but keeps the current session', function () {
    $user = User::factory()->create(['remember_token' => 'old-remember-token']);

    config(['session.driver' => 'database']);

    $this->actingAs($user)->get(route('profile.edit'))->assertOk();

    $currentSessionId = session()->getId();

    DB::table('sessions')->insert([
        ['id' => 'stolen-session', 'user_id' => $user->id, 'ip_address' => '198.51.100.9', 'user_agent' => 'Attacker', 'payload' => 'payload', 'last_activity' => now()->timestamp],
    ]);

    $this->withCookie(config('session.cookie'), $currentSessionId)
        ->patch(route('profile.update'), [
            'name' => $user->name,
            'email' => 'changed@example.com',
            'current_password' => 'password',
        ])
        ->assertSessionHasNoErrors();

    expect(DB::table('sessions')->where('id', $currentSessionId)->exists())->toBeTrue()
        ->and(DB::table('sessions')->where('id', 'stolen-session')->exists())->toBeFalse()
        ->and($user->refresh()->getRememberToken())->not->toBe('old-remember-token');
});

test('updating only the name does not revoke other sessions', function () {
    $user = User::factory()->create(['remember_token' => 'old-remember-token']);

    config(['session.driver' => 'database']);

    DB::table('sessions')->insert([
        'id' => 'other-device', 'user_id' => $user->id, 'ip_address' => '203.0.113.1', 'user_agent' => 'Other', 'payload' => 'payload', 'last_activity' => now()->timestamp,
    ]);

    $this->actingAs($user)
        ->patch(route('profile.update'), ['name' => 'Renamed', 'email' => $user->email])
        ->assertSessionHasNoErrors();

    expect(DB::table('sessions')->where('id', 'other-device')->exists())->toBeTrue()
        ->and($user->refresh()->getRememberToken())->toBe('old-remember-token');
});

test('deleting an account revokes pending password reset tokens and prevents resetting a newly registered account with the same email', function () {
    $email = 'reused@example.com';
    $user = User::factory()->create(['email' => $email]);
    $otherUser = User::factory()->create(['email' => 'other@example.com']);

    $staleToken = Password::broker()->createToken($user);
    $otherToken = Password::broker()->createToken($otherUser);

    expect(DB::table('password_reset_tokens')->where('email', $email)->exists())->toBeTrue()
        ->and(DB::table('password_reset_tokens')->where('email', $otherUser->email)->exists())->toBeTrue();

    $this
        ->actingAs($user)
        ->delete(route('profile.destroy'), [
            'password' => 'password',
        ])
        ->assertSessionHasNoErrors()
        ->assertRedirect('/');

    expect($user->fresh())->toBeNull()
        ->and(DB::table('password_reset_tokens')->where('email', $email)->exists())->toBeFalse()
        ->and(DB::table('password_reset_tokens')->where('email', $otherUser->email)->exists())->toBeTrue()
        ->and(Password::broker()->tokenExists($otherUser, $otherToken))->toBeTrue();

    $newAccount = User::factory()->create([
        'email' => $email,
        'password' => 'VictimNewPass123!',
    ]);

    expect(Password::broker()->tokenExists($newAccount, $staleToken))->toBeFalse();

    $this
        ->post(route('password.update'), [
            'token' => $staleToken,
            'email' => $email,
            'password' => 'AttackerPass123!',
            'password_confirmation' => 'AttackerPass123!',
        ])
        ->assertSessionHasErrors('email');

    expect(Hash::check('VictimNewPass123!', $newAccount->refresh()->password))->toBeTrue()
        ->and(Hash::check('AttackerPass123!', $newAccount->password))->toBeFalse();
});
