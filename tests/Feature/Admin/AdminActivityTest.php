<?php

use App\Models\User;
use App\Models\UserActivity;
use Inertia\Testing\AssertableInertia as Assert;

it('forbids non-admins from viewing the activity page', function () {
    $user = User::factory()->create(['is_admin' => false]);

    $this->actingAs($user)->get('/admin/activity')->assertForbidden();
});

it('shows the activity page for admins', function () {
    $admin = User::factory()->create([
        'is_admin' => true,
        'created_at' => now()->subDays(40),
    ]);

    $this->actingAs($admin)
        ->get('/admin/activity')
        ->assertOk()
        ->assertInertia(
            fn (Assert $page) => $page
                ->component('admin/activity')
                ->has('activities')
                ->has('activities.data')
                ->has('activities.links')
                ->has('activities.current_page')
                ->has('activities.last_page')
                ->has('activities.total')
                ->has('filters'),
        );
});

it('paginates the activity page for admins', function () {
    $admin = User::factory()->create([
        'is_admin' => true,
    ]);

    foreach (range(1, 21) as $number) {
        UserActivity::factory()->create([
            'action' => "Activity {$number}",
            'created_at' => now()->subMinutes(30 - $number),
            'updated_at' => now()->subMinutes(30 - $number),
            'user_id' => $admin->id,
        ]);
    }

    $this->actingAs($admin)
        ->get('/admin/activity?page=2')
        ->assertOk()
        ->assertInertia(
            fn (Assert $page) => $page
                ->where('activities.current_page', 2)
                ->where('activities.last_page', 2)
                ->where('activities.total', 21)
                ->has('activities.data', 1)
                ->where('activities.data.0.action', 'Activity 1'),
        );
});

it('filters subuser activity logs by type and search in the admin panel', function () {
    $admin = User::factory()->create(['is_admin' => true]);
    $owner = User::factory()->create(['is_admin' => false]);

    UserActivity::factory()->create([
        'user_id' => $owner->id,
        'action' => 'Added server subuser',
        'route_name' => 'client.servers.users.store',
        'method' => 'POST',
        'path' => '/server/1/users',
        'status_code' => 302,
        'context' => [
            'server_id' => 1,
            'server_name' => 'Alpha Node',
            'target_email' => 'teammate@example.com',
            'permissions' => ['control.console', 'file.read'],
            'outcome' => 'created',
            'admin_audit' => [
                'target_user_id' => null,
                'account_matched' => false,
            ],
        ],
    ]);

    UserActivity::factory()->create([
        'user_id' => $admin->id,
        'action' => 'Updated panel settings',
        'route_name' => 'admin.settings.update',
        'method' => 'PATCH',
        'path' => '/admin/settings',
        'status_code' => 302,
    ]);

    $this->actingAs($admin)
        ->get('/admin/activity?type=subusers&search=teammate@example.com')
        ->assertOk()
        ->assertInertia(
            fn (Assert $page) => $page
                ->where('filters.type', 'subusers')
                ->where('filters.search', 'teammate@example.com')
                ->has('activities.data', 1)
                ->where('activities.data.0.action', 'Added server subuser')
                ->where('activities.data.0.context.target_email', 'teammate@example.com')
                ->where('activities.data.0.context.admin_audit.account_matched', false),
        );
});
