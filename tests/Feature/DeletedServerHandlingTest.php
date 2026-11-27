<?php

use App\Models\Server;
use App\Models\User;
use App\Services\AppSettingsService;
use Inertia\Testing\AssertableInertia as Assert;

use function Pest\Laravel\actingAs;
use function Pest\Laravel\delete;
use function Pest\Laravel\get;
use function Pest\Laravel\getJson;
use function Pest\Laravel\postJson;
use function Pest\Laravel\withSession;

test('refreshing a deleted server page redirects to the dashboard with a warning flash', function (string $subpath) {
    $user = User::factory()->create();
    $server = Server::factory()->create(['user_id' => $user->id]);
    $deletedId = $server->id;
    $server->delete();

    actingAs($user);

    get("/server/{$deletedId}/{$subpath}")
        ->assertRedirect(route('home'))
        ->assertSessionHas('warning', 'Server not found or has been deleted.');
})->with(['console', 'files', 'settings', 'backups', 'users', 'workflows']);

test('deleted server id is pruned from recent_server_ids in session', function () {
    $user = User::factory()->create();
    $existingServer = Server::factory()->create(['user_id' => $user->id]);
    $deletedServer = Server::factory()->create(['user_id' => $user->id]);
    $deletedId = $deletedServer->id;
    $deletedServer->delete();

    actingAs($user);

    withSession(['recent_server_ids' => [$deletedId, $existingServer->id]])
        ->get("/server/{$deletedId}/console")
        ->assertRedirect(route('home'))
        ->assertSessionHas('recent_server_ids', [$existingServer->id]);
});

test('guests visiting a deleted server page are still redirected to login', function () {
    get('/server/999999/console')
        ->assertRedirect(route('login'));
});

test('api requests for a deleted server still return 404 json', function () {
    $user = User::factory()->create();

    actingAs($user);

    getJson('/api/client/servers/999999/websocket')->assertNotFound();
    postJson('/api/client/servers/999999/power', ['signal' => 'start'])->assertNotFound();
});

test('admin acting on a deleted server redirects to admin servers index with a warning flash', function () {
    $admin = User::factory()->create(['is_admin' => true]);

    actingAs($admin);

    delete('/admin/servers/999999')
        ->assertStatus(303)
        ->assertRedirect(route('admin.servers.index'))
        ->assertSessionHas('warning', 'Server not found or has been deleted.');
});

test('unknown web routes render the inertia 404 error page with 404 status', function () {
    $user = User::factory()->create();

    actingAs($user);

    get('/this-route-does-not-exist')
        ->assertNotFound()
        ->assertInertia(fn (Assert $page) => $page
            ->component('errors/error')
            ->where('status', 404)
            ->where('path', '/this-route-does-not-exist')
            ->where('method', 'GET'));
});

test('unknown web routes pass configured appName and themeCSS even when web middleware is skipped', function () {
    $settings = app(AppSettingsService::class);
    $settings->setAppName('Overnode Panel');
    $settings->setTheme('dracula');
    $expectedThemeCss = $settings->buildThemeCSS();

    config(['app.name' => 'FallbackName']);

    get('/unmatched-theme-check')
        ->assertNotFound()
        ->assertInertia(fn (Assert $page) => $page
            ->component('errors/error')
            ->where('status', 404)
            ->where('name', 'Overnode Panel')
            ->where('appName', 'Overnode Panel')
            ->where('themeCSS', $expectedThemeCss)
            ->where('path', '/unmatched-theme-check')
            ->where('method', 'GET'));
});

test('forbidden server access renders the inertia 403 error page with 403 status', function () {
    $owner = User::factory()->create();
    $otherUser = User::factory()->create();
    $server = Server::factory()->create(['user_id' => $owner->id]);

    actingAs($otherUser);

    get("/server/{$server->id}/console")
        ->assertForbidden()
        ->assertInertia(fn (Assert $page) => $page
            ->component('errors/error')
            ->where('status', 403));
});
