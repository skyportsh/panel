<?php

use App\Models\Allocation;
use App\Models\Backup;
use App\Models\Cargo;
use App\Models\FirewallRule;
use App\Models\Location;
use App\Models\Node;
use App\Models\NodeCredential;
use App\Models\Server;
use App\Models\ServerUser;
use App\Models\User;
use Illuminate\Support\Facades\Http;

use function Pest\Laravel\actingAs;
use function Pest\Laravel\delete;
use function Pest\Laravel\deleteJson;
use function Pest\Laravel\get;
use function Pest\Laravel\patch;
use function Pest\Laravel\post;
use function Pest\Laravel\postJson;
use function Pest\Laravel\putJson;

function serverSubuserPermissionsDependencies(): array
{
    $location = Location::factory()->create();
    $node = Node::factory()->create([
        'location_id' => $location->id,
        'fqdn' => 'node.example.com',
        'daemon_port' => 2800,
        'daemon_uuid' => 'node-uuid-1234',
        'use_ssl' => true,
    ]);
    NodeCredential::factory()->create([
        'node_id' => $node->id,
        'daemon_callback_token' => 'daemon-callback-secret',
    ]);
    $cargo = Cargo::factory()->create([
        'docker_images' => ['Java 21' => 'ghcr.io/skyport/java:21'],
    ]);
    $owner = User::factory()->create();
    $allocation = Allocation::factory()->create(['node_id' => $node->id]);

    $server = Server::factory()->create([
        'allocation_id' => $allocation->id,
        'backup_limit' => 5,
        'allocation_limit' => 3,
        'cargo_id' => $cargo->id,
        'name' => 'Subuser Server',
        'node_id' => $node->id,
        'status' => 'running',
        'user_id' => $owner->id,
    ]);
    $allocation->update(['server_id' => $server->id]);

    return [
        'node' => $node,
        'server' => $server,
        'owner' => $owner,
    ];
}

test('subuser with console permission can access console but not other pages', function () {
    $deps = serverSubuserPermissionsDependencies();
    $subuser = User::factory()->create();

    ServerUser::factory()->create([
        'server_id' => $deps['server']->id,
        'user_id' => $subuser->id,
        'permissions' => [ServerUser::PERMISSION_CONTROL_CONSOLE],
    ]);

    actingAs($subuser);

    get("/server/{$deps['server']->id}/console")->assertOk();
    get("/server/{$deps['server']->id}/files")->assertForbidden();
    get("/server/{$deps['server']->id}/settings")->assertForbidden();
    get("/server/{$deps['server']->id}/backups")->assertForbidden();
    get("/server/{$deps['server']->id}/databases")->assertForbidden();
    get("/server/{$deps['server']->id}/networking/allocations")->assertForbidden();
    get("/server/{$deps['server']->id}/networking/firewall")->assertForbidden();
    get("/server/{$deps['server']->id}/users")->assertForbidden();
});

test('granular power permissions allow only granted signals', function () {
    Http::fake();
    $deps = serverSubuserPermissionsDependencies();
    $subuser = User::factory()->create();

    ServerUser::factory()->create([
        'server_id' => $deps['server']->id,
        'user_id' => $subuser->id,
        'permissions' => [ServerUser::PERMISSION_CONTROL_CONSOLE, ServerUser::PERMISSION_CONTROL_START],
    ]);

    actingAs($subuser);

    postJson("/api/client/servers/{$deps['server']->id}/power", ['signal' => 'start'])->assertOk();
    postJson("/api/client/servers/{$deps['server']->id}/power", ['signal' => 'stop'])->assertForbidden();
    postJson("/api/client/servers/{$deps['server']->id}/power", ['signal' => 'restart'])->assertForbidden();
    postJson("/api/client/servers/{$deps['server']->id}/power", ['signal' => 'kill'])->assertForbidden();

    // Partial power permissions must NOT grant wildcard 'power' in websocket token
    $ws = get("/api/client/servers/{$deps['server']->id}/websocket")->assertOk();
    $token = (string) $ws->json('data.token');
    [$payloadHex] = explode('.', $token);
    $decoded = json_decode((string) hex2bin($payloadHex), true);

    expect($decoded['permissions'])->not->toContain('power');
    expect($decoded['permissions'])->toContain(ServerUser::PERMISSION_CONTROL_START);
});

test('subuser with control.start cannot reinstall the server via the web power route', function () {
    Http::fake();
    $deps = serverSubuserPermissionsDependencies();
    $subuser = User::factory()->create();

    ServerUser::factory()->create([
        'server_id' => $deps['server']->id,
        'user_id' => $subuser->id,
        'permissions' => [
            ServerUser::PERMISSION_CONTROL_CONSOLE,
            ServerUser::PERMISSION_CONTROL_START,
            ServerUser::PERMISSION_CONTROL_STOP,
            ServerUser::PERMISSION_CONTROL_RESTART,
            ServerUser::PERMISSION_CONTROL_KILL,
        ],
    ]);

    actingAs($subuser);

    postJson("/api/client/servers/{$deps['server']->id}/power", ['signal' => 'reinstall'])->assertForbidden();

    Http::assertNothingSent();
});

test('server owner can reinstall the server via the web power route', function () {
    Http::fake();
    $deps = serverSubuserPermissionsDependencies();

    actingAs($deps['owner']);

    postJson("/api/client/servers/{$deps['server']->id}/power", ['signal' => 'reinstall'])->assertOk();
});

test('subuser with all four granular power signals receives granular websocket keys without power or reinstall', function () {
    $deps = serverSubuserPermissionsDependencies();
    $subuser = User::factory()->create();

    ServerUser::factory()->create([
        'server_id' => $deps['server']->id,
        'user_id' => $subuser->id,
        'permissions' => [
            ServerUser::PERMISSION_CONTROL_CONSOLE,
            ServerUser::PERMISSION_CONTROL_START,
            ServerUser::PERMISSION_CONTROL_STOP,
            ServerUser::PERMISSION_CONTROL_RESTART,
            ServerUser::PERMISSION_CONTROL_KILL,
        ],
    ]);

    actingAs($subuser);

    $ws = get("/api/client/servers/{$deps['server']->id}/websocket")->assertOk();
    $token = (string) $ws->json('data.token');
    [$payloadHex] = explode('.', $token);
    $decoded = json_decode((string) hex2bin($payloadHex), true);

    expect($decoded['permissions'])
        ->toContain(
            ServerUser::PERMISSION_CONTROL_START,
            ServerUser::PERMISSION_CONTROL_STOP,
            ServerUser::PERMISSION_CONTROL_RESTART,
            ServerUser::PERMISSION_CONTROL_KILL,
        )
        ->not->toContain('power')
        ->not->toContain('control.reinstall')
        ->not->toContain('*');
});

test('legacy power umbrella subuser receives expanded websocket keys without power', function () {
    $deps = serverSubuserPermissionsDependencies();
    $subuser = User::factory()->create();

    ServerUser::factory()->create([
        'server_id' => $deps['server']->id,
        'user_id' => $subuser->id,
        'permissions' => [ServerUser::PERMISSION_CONSOLE, ServerUser::PERMISSION_POWER],
    ]);

    actingAs($subuser);

    $token = (string) get("/api/client/servers/{$deps['server']->id}/websocket")->assertOk()->json('data.token');
    $decoded = json_decode((string) hex2bin(explode('.', $token)[0]), true);

    expect($decoded['permissions'])
        ->toContain(ServerUser::PERMISSION_CONTROL_CONSOLE, ServerUser::PERMISSION_CONTROL_KILL)
        ->not->toContain('power')
        ->not->toContain('console')
        ->not->toContain('control.reinstall');
});

test('server owner receives wildcard websocket permissions', function () {
    $deps = serverSubuserPermissionsDependencies();

    actingAs($deps['owner']);

    $token = (string) get("/api/client/servers/{$deps['server']->id}/websocket")->assertOk()->json('data.token');
    $decoded = json_decode((string) hex2bin(explode('.', $token)[0]), true);

    expect($decoded['permissions'])->toBe(['*']);
});

test('granular file permissions isolate read, create, update, and delete', function () {
    Http::fake([
        'https://node.example.com:2800/*' => Http::response(['entries' => [], 'path' => '', 'parent_path' => null], 200),
    ]);
    $deps = serverSubuserPermissionsDependencies();
    $subuser = User::factory()->create();

    $su = ServerUser::factory()->create([
        'server_id' => $deps['server']->id,
        'user_id' => $subuser->id,
        'permissions' => [ServerUser::PERMISSION_FILE_READ],
    ]);

    actingAs($subuser);

    get("/server/{$deps['server']->id}/files")->assertOk();
    postJson("/api/client/servers/{$deps['server']->id}/files", ['path' => '', 'name' => 'test.txt'])->assertForbidden();
    putJson("/api/client/servers/{$deps['server']->id}/files/contents", ['path' => 'test.txt', 'contents' => 'hi'])->assertForbidden();
    deleteJson("/api/client/servers/{$deps['server']->id}/files", ['paths' => ['test.txt']])->assertForbidden();

    $su->update(['permissions' => [ServerUser::PERMISSION_FILE_READ, ServerUser::PERMISSION_FILE_CREATE]]);
    postJson("/api/client/servers/{$deps['server']->id}/files", ['path' => '', 'name' => 'test.txt'])->assertCreated();
    putJson("/api/client/servers/{$deps['server']->id}/files/contents", ['path' => 'test.txt', 'contents' => 'hi'])->assertForbidden();
    deleteJson("/api/client/servers/{$deps['server']->id}/files", ['paths' => ['test.txt']])->assertForbidden();
});

test('granular backup permissions isolate read, create, download, restore, and delete', function () {
    Http::fake();
    $deps = serverSubuserPermissionsDependencies();
    $subuser = User::factory()->create();
    $backup = Backup::factory()->create([
        'server_id' => $deps['server']->id,
        'status' => 'completed',
    ]);

    $su = ServerUser::factory()->create([
        'server_id' => $deps['server']->id,
        'user_id' => $subuser->id,
        'permissions' => [ServerUser::PERMISSION_BACKUP_READ],
    ]);

    actingAs($subuser);

    get("/server/{$deps['server']->id}/backups")->assertOk();
    post("/server/{$deps['server']->id}/backups", ['name' => 'Snapshot'])->assertForbidden();
    get("/server/{$deps['server']->id}/backups/{$backup->id}/download")->assertForbidden();
    post("/server/{$deps['server']->id}/backups/{$backup->id}/restore")->assertForbidden();
    delete("/server/{$deps['server']->id}/backups/{$backup->id}")->assertForbidden();

    $su->update(['permissions' => [ServerUser::PERMISSION_BACKUP_READ, ServerUser::PERMISSION_BACKUP_CREATE]]);
    post("/server/{$deps['server']->id}/backups", ['name' => 'Snapshot'])->assertRedirect();
    delete("/server/{$deps['server']->id}/backups/{$backup->id}")->assertForbidden();
});

test('granular allocation and firewall permissions isolate read vs mutations', function () {
    $deps = serverSubuserPermissionsDependencies();
    $extraAllocation = Allocation::factory()->create([
        'node_id' => $deps['node']->id,
        'server_id' => $deps['server']->id,
    ]);
    $rule = FirewallRule::factory()->create(['server_id' => $deps['server']->id]);
    $subuser = User::factory()->create();

    ServerUser::factory()->create([
        'server_id' => $deps['server']->id,
        'user_id' => $subuser->id,
        'permissions' => [ServerUser::PERMISSION_ALLOCATION_READ, ServerUser::PERMISSION_FIREWALL_READ],
    ]);

    actingAs($subuser);

    get("/server/{$deps['server']->id}/networking/allocations")->assertOk();
    post("/server/{$deps['server']->id}/networking/allocations")->assertForbidden();
    patch("/server/{$deps['server']->id}/networking/allocations/primary", ['allocation_id' => $extraAllocation->id])->assertForbidden();
    delete("/server/{$deps['server']->id}/networking/allocations/{$extraAllocation->id}")->assertForbidden();

    get("/server/{$deps['server']->id}/networking/firewall")->assertOk();
    post("/server/{$deps['server']->id}/networking/firewall", [
        'direction' => 'inbound',
        'action' => 'deny',
        'protocol' => 'tcp',
        'source' => '0.0.0.0/0',
        'port_start' => 25565,
    ])->assertForbidden();
    delete("/server/{$deps['server']->id}/networking/firewall/{$rule->id}")->assertForbidden();
});

test('granular settings permissions isolate read, rename, and startup', function () {
    Http::fake();
    $deps = serverSubuserPermissionsDependencies();
    $subuser = User::factory()->create();

    $su = ServerUser::factory()->create([
        'server_id' => $deps['server']->id,
        'user_id' => $subuser->id,
        'permissions' => [ServerUser::PERMISSION_SETTINGS_READ],
    ]);

    actingAs($subuser);

    get("/server/{$deps['server']->id}/settings")->assertOk();
    patch("/server/{$deps['server']->id}/settings/general", ['name' => 'Renamed'])->assertForbidden();
    patch("/server/{$deps['server']->id}/settings/startup", ['docker_image' => 'ghcr.io/skyport/java:21'])->assertForbidden();

    $su->update(['permissions' => [ServerUser::PERMISSION_SETTINGS_READ, ServerUser::PERMISSION_SETTINGS_RENAME]]);
    patch("/server/{$deps['server']->id}/settings/general", ['name' => 'Renamed'])->assertRedirect();
    patch("/server/{$deps['server']->id}/settings/startup", ['docker_image' => 'ghcr.io/skyport/java:21'])->assertForbidden();
});

test('legacy umbrella permissions remain backward compatible', function () {
    Http::fake();
    $deps = serverSubuserPermissionsDependencies();
    $subuser = User::factory()->create();

    ServerUser::factory()->create([
        'server_id' => $deps['server']->id,
        'user_id' => $subuser->id,
        'permissions' => [ServerUser::PERMISSION_POWER, ServerUser::PERMISSION_CONSOLE],
    ]);

    actingAs($subuser);

    get("/server/{$deps['server']->id}/console")->assertOk();
    postJson("/api/client/servers/{$deps['server']->id}/power", ['signal' => 'start'])->assertOk();
});
