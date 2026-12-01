<?php

use App\Models\Allocation;
use App\Models\Cargo;
use App\Models\Location;
use App\Models\Node;
use App\Models\NodeCredential;
use App\Models\Server;
use App\Models\ServerUser;
use App\Models\User;
use Illuminate\Http\Client\Request;
use Illuminate\Http\UploadedFile;
use Illuminate\Support\Facades\Http;
use Inertia\Testing\AssertableInertia as Assert;

use function Pest\Laravel\actingAs;
use function Pest\Laravel\deleteJson;
use function Pest\Laravel\get;
use function Pest\Laravel\getJson;
use function Pest\Laravel\patchJson;
use function Pest\Laravel\post;
use function Pest\Laravel\postJson;
use function Pest\Laravel\putJson;

function serverFilesDependencies(): array
{
    $location = Location::factory()->create();
    $node = Node::factory()->create([
        'daemon_port' => 2800,
        'daemon_uuid' => '550e8400-e29b-41d4-a716-446655440000',
        'fqdn' => 'node.example.com',
        'location_id' => $location->id,
        'use_ssl' => true,
    ]);
    $cargo = Cargo::factory()->create(['name' => 'Paper']);

    NodeCredential::factory()->create([
        'daemon_callback_token' => 'callback-token',
        'node_id' => $node->id,
    ]);

    $user = User::factory()->create();
    $server = Server::factory()->create([
        'allocation_id' => Allocation::factory()->create([
            'bind_ip' => '203.0.113.10',
            'ip_alias' => 'play.example.test',
            'node_id' => $node->id,
            'port' => 25565,
        ])->id,
        'cargo_id' => $cargo->id,
        'name' => 'Alpha',
        'node_id' => $node->id,
        'status' => 'offline',
        'user_id' => $user->id,
    ]);

    return [
        'server' => $server,
        'user' => $user,
    ];
}

test('server owner can view the files page', function () {
    Http::fake([
        'https://node.example.com:2800/api/daemon/servers/*/files*' => Http::response([
            'entries' => [
                [
                    'kind' => 'directory',
                    'last_modified_at' => 1_744_130_000,
                    'name' => 'plugins',
                    'path' => 'plugins',
                    'permissions' => '755',
                    'size_bytes' => null,
                ],
                [
                    'kind' => 'file',
                    'last_modified_at' => 1_744_130_100,
                    'name' => 'server.properties',
                    'path' => 'server.properties',
                    'permissions' => '644',
                    'size_bytes' => 128,
                ],
            ],
            'parent_path' => null,
            'path' => '',
        ]),
    ]);

    $dependencies = serverFilesDependencies();

    actingAs($dependencies['user']);

    get("/server/{$dependencies['server']->id}/files")
        ->assertOk()
        ->assertInertia(fn (Assert $page) => $page
            ->component('server/files')
            ->where('server.id', $dependencies['server']->id)
            ->where('directory.path', '')
            ->has('directory.entries', 2)
            ->where('directory.entries.0.name', 'plugins')
            ->where('directory.entries.1.name', 'server.properties'));

    Http::assertSent(fn ($request) => $request->url() === "https://node.example.com:2800/api/daemon/servers/{$dependencies['server']->id}/files?panel_version=".rawurlencode((string) config('app.version')).'&protocol_version='.config('app.protocol_version').'&path=&uuid=550e8400-e29b-41d4-a716-446655440000'
        && $request->hasHeader('Authorization', 'Bearer callback-token'));
});

test('files page shows daemon errors without crashing', function () {
    Http::fake([
        'https://node.example.com:2800/api/daemon/servers/*/files*' => Http::response([
            'message' => 'path must stay within the server volume',
        ], 422),
    ]);

    $dependencies = serverFilesDependencies();

    actingAs($dependencies['user']);

    get("/server/{$dependencies['server']->id}/files?path=../../etc")
        ->assertOk()
        ->assertInertia(fn (Assert $page) => $page
            ->where('directory', null)
            ->where('directoryError', 'path must stay within the server volume'));
});

test('server owner can open and save a file', function () {
    Http::fake([
        'https://node.example.com:2800/api/daemon/servers/*/files/contents*' => Http::sequence()
            ->push([
                'contents' => 'motd=Hello',
                'last_modified_at' => 1_744_130_200,
                'path' => 'server.properties',
                'permissions' => '644',
                'size_bytes' => 10,
            ])
            ->push([
                'message' => 'File saved successfully.',
                'ok' => true,
            ]),
    ]);

    $dependencies = serverFilesDependencies();

    actingAs($dependencies['user']);

    getJson("/api/client/servers/{$dependencies['server']->id}/files/contents?path=server.properties")
        ->assertOk()
        ->assertJsonPath('contents', 'motd=Hello');

    putJson("/api/client/servers/{$dependencies['server']->id}/files/contents", [
        'contents' => 'motd=Updated',
        'path' => 'server.properties',
    ])
        ->assertOk()
        ->assertJsonPath('message', 'File saved successfully.');
});

test('saving a file keeps its exact whitespace and trailing newline', function () {
    Http::fake([
        'https://node.example.com:2800/api/daemon/servers/*/files/contents*' => Http::response([
            'message' => 'File saved successfully.',
            'ok' => true,
        ]),
    ]);

    $dependencies = serverFilesDependencies();
    $contents = "  indented: true\nmotd=Updated\n\n";

    actingAs($dependencies['user']);

    putJson("/api/client/servers/{$dependencies['server']->id}/files/contents", [
        'contents' => $contents,
        'path' => ' config.yml ',
    ])->assertOk();

    Http::assertSent(fn (Request $request): bool => $request->method() === 'PUT'
        && $request['contents'] === $contents
        && $request['path'] === 'config.yml');
});

test('server owner can create files and directories', function () {
    Http::fake([
        'https://node.example.com:2800/api/daemon/servers/*/files/directories' => Http::response([
            'message' => 'Directory created successfully.',
            'ok' => true,
        ], 201),
        'https://node.example.com:2800/api/daemon/servers/*/files' => Http::response([
            'message' => 'File created successfully.',
            'ok' => true,
        ], 201),
    ]);

    $dependencies = serverFilesDependencies();

    actingAs($dependencies['user']);

    postJson("/api/client/servers/{$dependencies['server']->id}/files/directories", [
        'name' => 'plugins',
        'path' => '',
    ])
        ->assertCreated()
        ->assertJsonPath('message', 'Directory created successfully.');

    postJson("/api/client/servers/{$dependencies['server']->id}/files", [
        'name' => 'server.properties',
        'path' => '',
    ])
        ->assertCreated()
        ->assertJsonPath('message', 'File created successfully.');
});

test('server owner can delete files', function () {
    Http::fake([
        'https://node.example.com:2800/api/daemon/servers/*/files' => Http::response([
            'message' => 'Deleted 1 item.',
            'ok' => true,
        ]),
    ]);

    $dependencies = serverFilesDependencies();

    actingAs($dependencies['user']);

    deleteJson("/api/client/servers/{$dependencies['server']->id}/files", [
        'paths' => ['server.properties'],
    ])
        ->assertOk()
        ->assertJsonPath('message', 'Deleted 1 item.');
});

test('server owner can rename move copy chmod archive extract and upload files', function () {
    Http::fake([
        'https://node.example.com:2800/api/daemon/servers/*/files/rename' => Http::response([
            'message' => 'Item renamed successfully.',
            'ok' => true,
        ]),
        'https://node.example.com:2800/api/daemon/servers/*/files/move' => Http::response([
            'message' => 'Moved 1 item.',
            'ok' => true,
        ]),
        'https://node.example.com:2800/api/daemon/servers/*/files/copy' => Http::response([
            'message' => 'Copied 1 item.',
            'ok' => true,
        ]),
        'https://node.example.com:2800/api/daemon/servers/*/files/permissions' => Http::response([
            'message' => 'Permissions updated successfully.',
            'ok' => true,
        ]),
        'https://node.example.com:2800/api/daemon/servers/*/files/archive' => Http::response([
            'message' => 'Archive created successfully.',
            'ok' => true,
        ]),
        'https://node.example.com:2800/api/daemon/servers/*/files/extract' => Http::response([
            'message' => 'Archive extracted successfully.',
            'ok' => true,
        ]),
        'https://node.example.com:2800/api/daemon/servers/*/files/upload*' => Http::response([
            'message' => 'File uploaded successfully.',
            'ok' => true,
        ], 201),
    ]);

    $dependencies = serverFilesDependencies();

    actingAs($dependencies['user']);

    patchJson("/api/client/servers/{$dependencies['server']->id}/files/rename", [
        'name' => 'paper.jar',
        'path' => 'server.jar',
    ])
        ->assertOk()
        ->assertJsonPath('message', 'Item renamed successfully.');

    postJson("/api/client/servers/{$dependencies['server']->id}/files/move", [
        'destination' => 'plugins',
        'paths' => ['paper.jar'],
    ])
        ->assertOk()
        ->assertJsonPath('message', 'Moved 1 item.');

    postJson("/api/client/servers/{$dependencies['server']->id}/files/copy", [
        'destination' => 'plugins/backups',
        'paths' => ['paper.jar'],
    ])
        ->assertOk()
        ->assertJsonPath('message', 'Copied 1 item.');

    patchJson("/api/client/servers/{$dependencies['server']->id}/files/permissions", [
        'paths' => ['paper.jar'],
        'permissions' => '755',
    ])
        ->assertOk()
        ->assertJsonPath('message', 'Permissions updated successfully.');

    postJson("/api/client/servers/{$dependencies['server']->id}/files/archive", [
        'name' => 'plugins.zip',
        'path' => '',
        'paths' => ['plugins'],
    ])
        ->assertOk()
        ->assertJsonPath('message', 'Archive created successfully.');

    postJson("/api/client/servers/{$dependencies['server']->id}/files/extract", [
        'destination' => 'plugins',
        'path' => 'plugins.zip',
    ])
        ->assertOk()
        ->assertJsonPath('message', 'Archive extracted successfully.');

    post("/api/client/servers/{$dependencies['server']->id}/files/upload", [
        'path' => 'plugins',
        'file' => UploadedFile::fake()->create('plugin.jar', 64),
    ])
        ->assertCreated()
        ->assertJsonPath('message', 'File uploaded successfully.');

    Http::assertSentCount(7);
    Http::assertSent(fn ($request) => $request->url() === "https://node.example.com:2800/api/daemon/servers/{$dependencies['server']->id}/files/upload?name=plugin.jar&panel_version=".rawurlencode((string) config('app.version')).'&protocol_version='.config('app.protocol_version').'&path=plugins&uuid=550e8400-e29b-41d4-a716-446655440000&overwrite=true');
});

test('other users cannot access the files page', function () {
    $dependencies = serverFilesDependencies();

    actingAs(User::factory()->create());

    get("/server/{$dependencies['server']->id}/files")->assertForbidden();
});

test('subuser with file.create but not file.update uploads without overwrite', function () {
    Http::fake([
        'https://node.example.com:2800/api/daemon/servers/*/files/upload*' => Http::response(['message' => 'File uploaded successfully.', 'ok' => true]),
    ]);

    $dependencies = serverFilesDependencies();
    $subuser = User::factory()->create();

    ServerUser::factory()->create([
        'server_id' => $dependencies['server']->id,
        'user_id' => $subuser->id,
        'permissions' => [ServerUser::PERMISSION_FILE_READ, ServerUser::PERMISSION_FILE_CREATE],
    ]);

    actingAs($subuser);

    post("/api/client/servers/{$dependencies['server']->id}/files/upload", [
        'path' => 'plugins',
        'file' => UploadedFile::fake()->create('plugin.jar', 8),
    ])->assertCreated();

    Http::assertSent(fn ($request) => str_contains($request->url(), '/files/upload')
        && ! str_contains($request->url(), 'overwrite'));
});

test('subuser with file.create and file.update uploads with overwrite', function () {
    Http::fake([
        'https://node.example.com:2800/api/daemon/servers/*/files/upload*' => Http::response(['message' => 'File uploaded successfully.', 'ok' => true]),
    ]);

    $dependencies = serverFilesDependencies();
    $subuser = User::factory()->create();

    ServerUser::factory()->create([
        'server_id' => $dependencies['server']->id,
        'user_id' => $subuser->id,
        'permissions' => [ServerUser::PERMISSION_FILE_CREATE, ServerUser::PERMISSION_FILE_UPDATE],
    ]);

    actingAs($subuser);

    post("/api/client/servers/{$dependencies['server']->id}/files/upload", [
        'path' => 'plugins',
        'file' => UploadedFile::fake()->create('plugin.jar', 8),
    ])->assertCreated();

    Http::assertSent(fn ($request) => str_contains($request->url(), '/files/upload')
        && str_contains($request->url(), '&overwrite=true'));
});
