<?php

use App\Models\User;
use Inertia\Testing\AssertableInertia as Assert;

test('non-admin cannot access admin users page', function () {
    $user = User::factory()->create(['is_admin' => false]);

    $this->actingAs($user)
        ->get('/admin/users')
        ->assertForbidden();
});

test('admin can access users page', function () {
    $admin = User::factory()->create(['is_admin' => true]);

    $this->actingAs($admin)
        ->get('/admin/users')
        ->assertOk()
        ->assertInertia(fn (Assert $page) => $page
            ->component('admin/users')
            ->has('users.data')
            ->has('filters'),
        );
});

test('admin can filter admin users only', function () {
    $admin = User::factory()->create(['is_admin' => true, 'name' => 'Admin User']);
    User::factory()->create(['is_admin' => false, 'name' => 'Regular User']);

    $this->actingAs($admin)
        ->get('/admin/users?admin_only=1')
        ->assertOk()
        ->assertInertia(fn (Assert $page) => $page
            ->has('users.data', 1)
            ->where('users.data.0.name', 'Admin User')
            ->where('filters.admin_only', true),
        );
});

test('admin can search users', function () {
    $admin = User::factory()->create(['is_admin' => true, 'name' => 'Admin User']);
    User::factory()->create(['name' => 'Alice Smith', 'email' => 'alice@example.com']);
    User::factory()->create(['name' => 'Bob Jones', 'email' => 'bob@example.com']);

    $this->actingAs($admin)
        ->get('/admin/users?search=Alice')
        ->assertOk()
        ->assertInertia(fn (Assert $page) => $page
            ->has('users.data', 1)
            ->where('users.data.0.name', 'Alice Smith'),
        );
});

test('admin users page paginates results', function () {
    $admin = User::factory()->create([
        'is_admin' => true,
        'updated_at' => now(),
    ]);

    foreach (range(1, 11) as $number) {
        User::factory()->create([
            'name' => "User {$number}",
            'updated_at' => now()->subMinutes(20 - $number),
        ]);
    }

    $this->actingAs($admin)
        ->get('/admin/users?page=2')
        ->assertOk()
        ->assertInertia(fn (Assert $page) => $page
            ->where('users.current_page', 2)
            ->where('users.last_page', 2)
            ->where('users.total', 12)
            ->has('users.data', 2)
            ->where('users.data.0.name', 'User 2')
            ->where('users.data.1.name', 'User 1'),
        );
});

test('admin can update a user name and email', function () {
    $admin = User::factory()->create(['is_admin' => true]);
    $user = User::factory()->create(['name' => 'Old Name', 'email' => 'old@example.com']);

    $this->actingAs($admin)
        ->patch("/admin/users/{$user->id}", [
            'name' => 'New Name',
            'email' => 'new@example.com',
        ])
        ->assertRedirect();

    $user->refresh();
    expect($user->name)->toBe('New Name');
    expect($user->email)->toBe('new@example.com');
});

test('admin cannot update user with duplicate email', function () {
    $admin = User::factory()->create(['is_admin' => true]);
    User::factory()->create(['email' => 'taken@example.com']);
    $user = User::factory()->create();

    $this->actingAs($admin)
        ->patch("/admin/users/{$user->id}", [
            'name' => $user->name,
            'email' => 'taken@example.com',
        ])
        ->assertSessionHasErrors('email');
});

test('admin can suspend a user', function () {
    $admin = User::factory()->create(['is_admin' => true]);
    $user = User::factory()->create(['suspended_at' => null]);

    $this->actingAs($admin)
        ->post("/admin/users/{$user->id}/suspend")
        ->assertRedirect();

    expect($user->fresh()->suspended_at)->not->toBeNull();
});

test('admin cannot suspend themselves', function () {
    $admin = User::factory()->create(['is_admin' => true]);

    $this->actingAs($admin)
        ->post("/admin/users/{$admin->id}/suspend")
        ->assertSessionHasErrors('suspend');

    expect($admin->fresh()->suspended_at)->toBeNull();
});

test('admin can unsuspend a user', function () {
    $admin = User::factory()->create(['is_admin' => true]);
    $user = User::factory()->create(['suspended_at' => now()]);

    $this->actingAs($admin)
        ->post("/admin/users/{$user->id}/unsuspend")
        ->assertRedirect();

    expect($user->fresh()->suspended_at)->toBeNull();
});

test('admin can impersonate a user', function () {
    $admin = User::factory()->create(['is_admin' => true]);
    $user = User::factory()->create();

    $this->actingAs($admin)
        ->post("/admin/users/{$user->id}/impersonate")
        ->assertRedirect(route('home'));

    expect(auth()->id())->toBe($user->id);
    expect(session('impersonator_id'))->toBe($admin->id);
});

test('admin cannot impersonate themselves', function () {
    $admin = User::factory()->create(['is_admin' => true]);

    $this->actingAs($admin)
        ->post("/admin/users/{$admin->id}/impersonate")
        ->assertSessionHasErrors('impersonate');

    expect(auth()->id())->toBe($admin->id);
    expect(session()->has('impersonator_id'))->toBeFalse();
});

test('admin cannot impersonate another admin', function () {
    $admin = User::factory()->create(['is_admin' => true]);
    $otherAdmin = User::factory()->create(['is_admin' => true]);

    $this->actingAs($admin)
        ->post("/admin/users/{$otherAdmin->id}/impersonate")
        ->assertSessionHasErrors('impersonate');

    expect(auth()->id())->toBe($admin->id);
    expect(session()->has('impersonator_id'))->toBeFalse();
});

test('admin cannot impersonate a suspended user', function () {
    $admin = User::factory()->create(['is_admin' => true]);
    $suspendedUser = User::factory()->create(['suspended_at' => now()]);

    $this->actingAs($admin)
        ->post("/admin/users/{$suspendedUser->id}/impersonate")
        ->assertSessionHasErrors('impersonate');

    expect(auth()->id())->toBe($admin->id);
    expect(session()->has('impersonator_id'))->toBeFalse();
});

test('impersonating clears password confirmation timestamp and isolates session across principals', function () {
    $admin = User::factory()->create(['is_admin' => true]);
    $user = User::factory()->create();

    $this->actingAs($admin)
        ->withSession([
            'auth.password_confirmed_at' => time(),
            'url.intended' => '/admin/settings',
            'recent_server_ids' => [1, 2],
        ]);

    $previousSessionId = session()->getId();
    $previousToken = session()->token();

    $this->post("/admin/users/{$user->id}/impersonate")
        ->assertRedirect(route('home'));

    expect(auth()->id())->toBe($user->id);
    expect(session('impersonator_id'))->toBe($admin->id);
    expect(session()->getId())->not->toBe($previousSessionId);
    expect(session()->token())->not->toBe($previousToken);
    expect(session()->has('auth.password_confirmed_at'))->toBeFalse();
    expect(session()->has('url.intended'))->toBeFalse();
    expect(session()->has('recent_server_ids'))->toBeFalse();

    $this->getJson(route('password.confirmation'))
        ->assertOk()
        ->assertExactJson(['confirmed' => false]);
});

test('impersonating returns Inertia full-reload location header for Inertia requests', function () {
    $admin = User::factory()->create(['is_admin' => true]);
    $user = User::factory()->create();

    $this->actingAs($admin)
        ->withHeader('X-Inertia', 'true')
        ->post("/admin/users/{$user->id}/impersonate")
        ->assertStatus(409)
        ->assertHeader('X-Inertia-Location', route('home'));
});

test('non-admin cannot impersonate a user', function () {
    $nonAdmin = User::factory()->create(['is_admin' => false]);
    $target = User::factory()->create();

    $this->actingAs($nonAdmin)
        ->post("/admin/users/{$target->id}/impersonate")
        ->assertForbidden();

    expect(auth()->id())->toBe($nonAdmin->id);
    expect(session()->has('impersonator_id'))->toBeFalse();
});

test('impersonating user cannot start nested impersonation', function () {
    $originalAdmin = User::factory()->create(['is_admin' => true]);
    $promotedTarget = User::factory()->create(['is_admin' => true]);
    $thirdUser = User::factory()->create();

    $this->actingAs($promotedTarget)
        ->withSession(['impersonator_id' => $originalAdmin->id])
        ->post("/admin/users/{$thirdUser->id}/impersonate")
        ->assertSessionHasErrors('impersonate');

    expect(auth()->id())->toBe($promotedTarget->id);
    expect(session('impersonator_id'))->toBe($originalAdmin->id);
});

test('impersonating user can stop impersonating and clears cross-principal session state', function () {
    $admin = User::factory()->create(['is_admin' => true]);
    $user = User::factory()->create();

    $this->actingAs($user)
        ->withSession([
            'impersonator_id' => $admin->id,
            'auth.password_confirmed_at' => time(),
            'url.intended' => '/settings/security',
            'recent_server_ids' => [9],
        ]);

    $previousSessionId = session()->getId();
    $previousToken = session()->token();

    $this->post('/admin/stop-impersonating')
        ->assertRedirect(route('admin.users.index'));

    expect(auth()->id())->toBe($admin->id);
    expect(session()->getId())->not->toBe($previousSessionId);
    expect(session()->token())->not->toBe($previousToken);
    expect(session()->has('impersonator_id'))->toBeFalse();
    expect(session()->has('auth.password_confirmed_at'))->toBeFalse();
    expect(session()->has('url.intended'))->toBeFalse();
    expect(session()->has('recent_server_ids'))->toBeFalse();

    $this->getJson(route('password.confirmation'))
        ->assertOk()
        ->assertExactJson(['confirmed' => false]);
});

test('stopping impersonation returns Inertia full-reload location header for Inertia requests', function () {
    $admin = User::factory()->create(['is_admin' => true]);
    $user = User::factory()->create();

    $this->actingAs($user)
        ->withSession(['impersonator_id' => $admin->id])
        ->withHeader('X-Inertia', 'true')
        ->post('/admin/stop-impersonating')
        ->assertStatus(409)
        ->assertHeader('X-Inertia-Location', route('admin.users.index'));
});

test('stopping impersonation without impersonator session redirects home and preserves password confirmation', function () {
    $user = User::factory()->create();
    $confirmedAt = time();

    $this->actingAs($user)
        ->withSession(['auth.password_confirmed_at' => $confirmedAt])
        ->post('/admin/stop-impersonating')
        ->assertRedirect(route('home'));

    expect(auth()->id())->toBe($user->id);
    expect(session('auth.password_confirmed_at'))->toBe($confirmedAt);
});

test('stopping impersonation logs out without rotating target remember token if original admin was demoted or suspended', function (array $adminUpdates) {
    $admin = User::factory()->create(['is_admin' => true]);
    $user = User::factory()->create(['remember_token' => 'target-remember-token']);

    $admin->update($adminUpdates);

    $this->actingAs($user)
        ->withSession([
            'impersonator_id' => $admin->id,
            'auth.password_confirmed_at' => time(),
        ])
        ->post('/admin/stop-impersonating')
        ->assertRedirect(route('login'));

    $this->assertGuest();
    expect(session()->has('impersonator_id'))->toBeFalse();
    expect(session()->has('auth.password_confirmed_at'))->toBeFalse();
    expect($user->fresh()->remember_token)->toBe('target-remember-token');
})->with([
    'demoted admin' => [['is_admin' => false]],
    'suspended admin' => [['suspended_at' => now()]],
]);

test('stopping impersonation logs out if original admin no longer exists', function () {
    $user = User::factory()->create(['remember_token' => 'target-remember-token']);

    $this->actingAs($user)
        ->withSession([
            'impersonator_id' => 999999,
            'auth.password_confirmed_at' => time(),
        ])
        ->post('/admin/stop-impersonating')
        ->assertRedirect(route('login'));

    $this->assertGuest();
    expect(session()->has('impersonator_id'))->toBeFalse();
    expect(session()->has('auth.password_confirmed_at'))->toBeFalse();
    expect($user->fresh()->remember_token)->toBe('target-remember-token');
});

test('active impersonation session is terminated if original admin is demoted or suspended mid-session', function (array $adminUpdates) {
    $admin = User::factory()->create(['is_admin' => true]);
    $user = User::factory()->create(['remember_token' => 'target-remember-token']);

    $admin->update($adminUpdates);

    $this->actingAs($user)
        ->withSession(['impersonator_id' => $admin->id])
        ->get(route('home'))
        ->assertRedirect(route('login'));

    $this->assertGuest();
    expect(session()->has('impersonator_id'))->toBeFalse();
    expect($user->fresh()->remember_token)->toBe('target-remember-token');
})->with([
    'demoted admin' => [['is_admin' => false]],
    'suspended admin' => [['suspended_at' => now()]],
]);

test('admin can create a user', function () {
    $admin = User::factory()->create(['is_admin' => true]);

    $this->actingAs($admin)
        ->post('/admin/users', [
            'name' => 'New User',
            'email' => 'newuser@example.com',
            'password' => 'StrongPass123!',
        ])
        ->assertRedirect();

    $user = User::where('email', 'newuser@example.com')->first();
    expect($user)->not->toBeNull();
    expect($user->name)->toBe('New User');
});

test('admin can create an admin user', function () {
    $admin = User::factory()->create(['is_admin' => true]);

    $this->actingAs($admin)
        ->post('/admin/users', [
            'name' => 'Admin Person',
            'email' => 'adminperson@example.com',
            'password' => 'StrongPass123!',
            'is_admin' => true,
        ])
        ->assertRedirect();

    $user = User::where('email', 'adminperson@example.com')->first();
    expect($user)->not->toBeNull();
    expect($user->is_admin)->toBeTrue();
});

test('admin cannot create user with duplicate email', function () {
    $admin = User::factory()->create(['is_admin' => true]);
    User::factory()->create(['email' => 'taken@example.com']);

    $this->actingAs($admin)
        ->post('/admin/users', [
            'name' => 'Another User',
            'email' => 'taken@example.com',
            'password' => 'StrongPass123!',
        ])
        ->assertSessionHasErrors('email');
});

test('admin cannot create user with short password', function () {
    $admin = User::factory()->create(['is_admin' => true]);

    $this->actingAs($admin)
        ->post('/admin/users', [
            'name' => 'New User',
            'email' => 'newuser@example.com',
            'password' => 'short',
        ])
        ->assertSessionHasErrors('password');
});

test('admin cannot create user with a weak password', function () {
    $admin = User::factory()->create(['is_admin' => true]);

    $this->actingAs($admin)
        ->post('/admin/users', [
            'name' => 'Weak Password User',
            'email' => 'weak@example.com',
            'password' => 'password123',
        ])
        ->assertSessionHasErrors('password');
});

test('non-admin cannot create users', function () {
    $user = User::factory()->create(['is_admin' => false]);

    $this->actingAs($user)
        ->post('/admin/users', [
            'name' => 'Hack',
            'email' => 'hack@x.com',
            'password' => 'StrongPass123!',
        ])
        ->assertForbidden();
});

test('admin can delete a user', function () {
    $admin = User::factory()->create(['is_admin' => true]);
    $user = User::factory()->create();

    $this->actingAs($admin)
        ->delete("/admin/users/{$user->id}")
        ->assertRedirect();

    expect(User::find($user->id))->toBeNull();
});

test('admin cannot delete themselves', function () {
    $admin = User::factory()->create(['is_admin' => true]);

    $this->actingAs($admin)
        ->delete("/admin/users/{$admin->id}")
        ->assertSessionHasErrors('delete');

    expect(User::find($admin->id))->not->toBeNull();
});

test('admin can bulk delete users', function () {
    $admin = User::factory()->create(['is_admin' => true]);
    $users = User::factory()->count(3)->create();

    $this->actingAs($admin)
        ->delete('/admin/users/bulk-destroy', [
            'ids' => $users->pluck('id')->all(),
        ])
        ->assertRedirect();

    expect(User::whereIn('id', $users->pluck('id'))->count())->toBe(0);
});

test('admin cannot bulk delete themselves', function () {
    $admin = User::factory()->create(['is_admin' => true]);
    $user = User::factory()->create();

    $this->actingAs($admin)
        ->delete('/admin/users/bulk-destroy', [
            'ids' => [$admin->id, $user->id],
        ])
        ->assertRedirect();

    expect(User::find($admin->id))->not->toBeNull();
    expect(User::find($user->id))->toBeNull();
});

test('non-admin cannot delete users', function () {
    $user = User::factory()->create(['is_admin' => false]);
    $target = User::factory()->create();

    $this->actingAs($user)
        ->delete("/admin/users/{$target->id}")
        ->assertForbidden();
});

test('non-admin cannot update users', function () {
    $user = User::factory()->create(['is_admin' => false]);
    $target = User::factory()->create();

    $this->actingAs($user)
        ->patch("/admin/users/{$target->id}", [
            'name' => 'Hack',
            'email' => 'hack@x.com',
        ])
        ->assertForbidden();
});
