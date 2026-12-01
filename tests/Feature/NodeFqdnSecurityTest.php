<?php

use App\Models\Allocation;
use App\Models\Backup;
use App\Models\Cargo;
use App\Models\Location;
use App\Models\Node;
use App\Models\NodeCredential;
use App\Models\Server;
use App\Models\User;
use App\Rules\ValidNodeFqdn;
use App\Services\NodeRemoteUpdateService;
use App\Services\ServerFilesystemService;
use App\Services\ServerPowerService;
use App\Services\ServerRemoteUpdateService;
use App\Services\ServerTransferService;
use App\Services\ServerWebsocketTokenService;
use Illuminate\Http\UploadedFile;
use Illuminate\Support\Facades\Http;

use function Pest\Laravel\actingAs;
use function Pest\Laravel\get;
use function Pest\Laravel\patch;
use function Pest\Laravel\post;

dataset('malicious node fqdns', [
    'imds url fragment injection' => ['169.254.169.254:80/latest/meta-data/iam/security-credentials/#'],
    'imds url query injection' => ['169.254.169.254:80/latest/meta-data/?'],
    'imds direct ipv4' => ['169.254.169.254'],
    'link-local ipv4' => ['169.254.0.1'],
    'unspecified ipv4' => ['0.0.0.0'],
    'userinfo authority injection' => ['evil@169.254.169.254'],
    'scheme injection' => ['http://node.example.com'],
    'path injection' => ['node.example.com/api/evil'],
    'backslash path injection' => ['node.example.com\\evil'],
    'port injection' => ['node.example.com:8080'],
    'fragment injection' => ['node.example.com#frag'],
    'query injection' => ['node.example.com?foo=bar'],
    'embedded newline injection' => ["node.example.com\nevil.com"],
    'embedded crlf injection' => ["node.example.com\r\nX-Injected: 1"],
    'embedded whitespace' => ['node .example.com'],
    'decimal ipv4 imds' => ['2852039166'],
    'shorthand ipv4 imds' => ['169.254.43518'],
    'hex ipv4 imds' => ['0xa9fea9fe'],
    'dotted hex ipv4 imds' => ['0xa9.0xfe.0xa9.0xfe'],
    'mixed hex ipv4 imds' => ['169.254.0xa9fe'],
    'octal ipv4 imds' => ['0251.0376.0251.0376'],
    'out of range ipv4' => ['999.999.999.999'],
    'gcp bare metadata hostname' => ['metadata'],
    'gcp metadata hostname' => ['metadata.google.internal'],
    'gcp metadata short hostname' => ['metadata.goog'],
    'aws ec2 metadata hostname' => ['instance-data.ec2.internal'],
    'bracketed ipv6' => ['[::1]'],
    'unbracketed ipv6' => ['::1'],
    'trailing dot' => ['node.example.com.'],
    'leading hyphen' => ['-node.example.com'],
    'percent encoded' => ['node%2eexample.com'],
]);

dataset('valid node fqdns', [
    'standard fqdn' => ['node-01.example.com'],
    'multi-level subdomain' => ['eu-west-1.nodes.skyport.sh'],
    'localhost' => ['localhost'],
    'docker service hostname' => ['skyportd'],
    'public ipv4' => ['203.0.113.10'],
    'lan ipv4' => ['192.168.1.50'],
    'loopback ipv4' => ['127.0.0.1'],
]);

it('rejects malicious fqdn payloads when creating a node', function (string $fqdn) {
    $admin = User::factory()->create(['is_admin' => true]);
    $location = Location::factory()->create();

    actingAs($admin);

    post('/admin/nodes', [
        'name' => 'Malicious Node',
        'location_id' => $location->id,
        'fqdn' => $fqdn,
        'daemon_port' => 2800,
        'sftp_port' => 3128,
        'use_ssl' => false,
    ])->assertSessionHasErrors('fqdn');

    expect(Node::query()->where('name', 'Malicious Node')->exists())->toBeFalse();
})->with('malicious node fqdns');

it('rejects malicious fqdn payloads when updating a node', function (string $fqdn) {
    $admin = User::factory()->create(['is_admin' => true]);
    $location = Location::factory()->create();
    $node = Node::factory()->create([
        'location_id' => $location->id,
        'fqdn' => 'safe-node.example.com',
    ]);

    actingAs($admin);

    patch("/admin/nodes/{$node->id}", [
        'name' => $node->name,
        'location_id' => $location->id,
        'fqdn' => $fqdn,
        'daemon_port' => 2800,
        'sftp_port' => 3128,
        'use_ssl' => false,
    ])->assertSessionHasErrors('fqdn');

    expect($node->fresh()?->fqdn)->toBe('safe-node.example.com');
})->with('malicious node fqdns');

it('accepts valid hostnames and ipv4 addresses when creating a node', function (string $fqdn) {
    $admin = User::factory()->create(['is_admin' => true]);
    $location = Location::factory()->create();

    actingAs($admin);

    post('/admin/nodes', [
        'name' => 'Valid Node '.md5($fqdn),
        'location_id' => $location->id,
        'fqdn' => $fqdn,
        'daemon_port' => 2800,
        'sftp_port' => 3128,
        'use_ssl' => false,
    ])->assertSessionDoesntHaveErrors();

    expect(Node::query()->where('fqdn', $fqdn)->exists())->toBeTrue();
})->with('valid node fqdns');

it('validates ValidNodeFqdn directly for edge cases including trailing newlines', function () {
    expect(ValidNodeFqdn::isValid("node.example.com\n"))->toBeFalse();
    expect(ValidNodeFqdn::isValid(''))->toBeFalse();
    expect(ValidNodeFqdn::isValid(str_repeat('a', 64).'.example.com'))->toBeFalse();
    expect(ValidNodeFqdn::isValid(str_repeat('a.', 127).'com'))->toBeFalse();
    expect(ValidNodeFqdn::isValid('node-01.example.com'))->toBeTrue();
});

it('fails closed without sending any http request when a persisted node has a poisoned fqdn', function () {
    Http::fake();

    $admin = User::factory()->create(['is_admin' => true]);
    $location = Location::factory()->create();
    $node = Node::factory()->create([
        'location_id' => $location->id,
        'fqdn' => '169.254.169.254:80/latest/meta-data/iam/security-credentials/#',
        'daemon_port' => 2800,
        'daemon_uuid' => '550e8400-e29b-41d4-a716-446655440099',
        'status' => 'online',
        'use_ssl' => false,
    ]);
    NodeCredential::factory()->create([
        'node_id' => $node->id,
        'daemon_callback_token' => 'secret-callback-token',
    ]);
    $allocation = Allocation::factory()->create(['node_id' => $node->id]);
    $cargo = Cargo::factory()->create();
    $server = Server::factory()->create([
        'node_id' => $node->id,
        'allocation_id' => $allocation->id,
        'cargo_id' => $cargo->id,
        'user_id' => $admin->id,
    ]);
    $backup = Backup::query()->create([
        'server_id' => $server->id,
        'uuid' => '550e8400-e29b-41d4-a716-446655440010',
        'name' => 'nightly',
        'status' => 'completed',
    ]);

    $remoteUpdateService = app(ServerRemoteUpdateService::class);
    expect($remoteUpdateService->downloadInstallLog($server))->toBeNull();
    expect($remoteUpdateService->push($server))->toBeFalse();
    expect($remoteUpdateService->delete($server))->toBeFalse();

    expect(app(NodeRemoteUpdateService::class)->push($node, $node))->toBeFalse();

    expect(fn () => app(ServerPowerService::class)->dispatch($server, 'start'))
        ->toThrow(InvalidArgumentException::class);

    expect(fn () => app(ServerWebsocketTokenService::class)->issue($server))
        ->toThrow(InvalidArgumentException::class);

    expect(fn () => app(ServerFilesystemService::class)->listDirectory($server))
        ->toThrow(InvalidArgumentException::class);

    actingAs($admin);

    get("/admin/servers/{$server->id}/install-log")
        ->assertRedirect()
        ->assertSessionHas('warning');

    get("/server/{$server->id}/backups/{$backup->id}/download")
        ->assertRedirect()
        ->assertSessionHas('warning');

    Http::assertNothingSent();
});

it('does not follow http redirects during downloadInstallLog', function () {
    Http::fake([
        'http://node.example.com:2800/api/daemon/servers/*/install-log*' => Http::response(
            '',
            302,
            ['Location' => 'http://169.254.169.254/latest/meta-data/'],
        ),
        'http://169.254.169.254/*' => Http::response('SECRET_IMDS_CREDENTIALS', 200),
    ]);

    $location = Location::factory()->create();
    $node = Node::factory()->create([
        'location_id' => $location->id,
        'fqdn' => 'node.example.com',
        'daemon_port' => 2800,
        'daemon_uuid' => '550e8400-e29b-41d4-a716-446655440098',
        'use_ssl' => false,
    ]);
    NodeCredential::factory()->create([
        'node_id' => $node->id,
        'daemon_callback_token' => 'callback-token',
    ]);
    $allocation = Allocation::factory()->create(['node_id' => $node->id]);
    $cargo = Cargo::factory()->create();
    $user = User::factory()->create();
    $server = Server::factory()->create([
        'node_id' => $node->id,
        'allocation_id' => $allocation->id,
        'cargo_id' => $cargo->id,
        'user_id' => $user->id,
    ]);

    $result = app(ServerRemoteUpdateService::class)->downloadInstallLog($server);

    expect($result)->toBeNull();
    Http::assertNotSent(fn ($request) => str_contains($request->url(), '169.254.169.254'));
});

it('pins install log download content type to text/plain and sets nosniff', function () {
    Http::fake([
        'http://node.example.com:2800/api/daemon/servers/*/install-log*' => Http::response(
            '<script>alert(1)</script>',
            200,
            ['Content-Type' => 'text/html; charset=utf-8'],
        ),
    ]);

    $admin = User::factory()->create(['is_admin' => true]);
    $location = Location::factory()->create();
    $node = Node::factory()->create([
        'location_id' => $location->id,
        'fqdn' => 'node.example.com',
        'daemon_port' => 2800,
        'daemon_uuid' => '550e8400-e29b-41d4-a716-446655440097',
        'use_ssl' => false,
    ]);
    NodeCredential::factory()->create([
        'node_id' => $node->id,
        'daemon_callback_token' => 'callback-token',
    ]);
    $allocation = Allocation::factory()->create(['node_id' => $node->id]);
    $cargo = Cargo::factory()->create();
    $server = Server::factory()->create([
        'node_id' => $node->id,
        'allocation_id' => $allocation->id,
        'cargo_id' => $cargo->id,
        'user_id' => $admin->id,
    ]);

    actingAs($admin);

    $response = get("/admin/servers/{$server->id}/install-log");

    $response->assertSuccessful();
    $response->assertHeader('content-type', 'text/plain; charset=utf-8');
    $response->assertHeader('x-content-type-options', 'nosniff');
});

it('rejects 3xx redirects in ServerFilesystemService uploadFile and listDirectory', function () {
    Http::fake([
        'http://node.example.com:2800/api/daemon/servers/*/files/upload*' => Http::response(
            '',
            302,
            ['Location' => 'http://169.254.169.254/latest/meta-data/'],
        ),
        'http://node.example.com:2800/api/daemon/servers/*/files*' => Http::response(
            ['entries' => [], 'parent_path' => null, 'path' => '/'],
            302,
            ['Location' => 'http://169.254.169.254/latest/meta-data/'],
        ),
    ]);

    $location = Location::factory()->create();
    $node = Node::factory()->create([
        'location_id' => $location->id,
        'fqdn' => 'node.example.com',
        'daemon_port' => 2800,
        'daemon_uuid' => '550e8400-e29b-41d4-a716-446655440096',
        'use_ssl' => false,
    ]);
    NodeCredential::factory()->create([
        'node_id' => $node->id,
        'daemon_callback_token' => 'callback-token',
    ]);
    $allocation = Allocation::factory()->create(['node_id' => $node->id]);
    $cargo = Cargo::factory()->create();
    $user = User::factory()->create();
    $server = Server::factory()->create([
        'node_id' => $node->id,
        'allocation_id' => $allocation->id,
        'cargo_id' => $cargo->id,
        'user_id' => $user->id,
    ]);

    $filesystem = app(ServerFilesystemService::class);
    $file = UploadedFile::fake()->createWithContent('test.txt', 'hello');

    expect(fn () => $filesystem->uploadFile($server, '/', $file))
        ->toThrow(InvalidArgumentException::class, 'The file could not be uploaded to the server.');

    expect(fn () => $filesystem->listDirectory($server))
        ->toThrow(InvalidArgumentException::class, 'The daemon could not complete the filesystem request.');

    Http::assertNotSent(fn ($request) => str_contains($request->url(), '169.254.169.254'));
});

it('redirects with warning instead of streaming corrupt archive when backup download gets 3xx or error', function () {
    Http::fake([
        'http://node.example.com:2800/api/daemon/servers/*/backups/*/download*' => Http::response(
            '<html>Redirecting...</html>',
            302,
            ['Location' => 'http://169.254.169.254/latest/meta-data/'],
        ),
    ]);

    $admin = User::factory()->create(['is_admin' => true]);
    $location = Location::factory()->create();
    $node = Node::factory()->create([
        'location_id' => $location->id,
        'fqdn' => 'node.example.com',
        'daemon_port' => 2800,
        'daemon_uuid' => '550e8400-e29b-41d4-a716-446655440095',
        'use_ssl' => false,
    ]);
    NodeCredential::factory()->create([
        'node_id' => $node->id,
        'daemon_callback_token' => 'callback-token',
    ]);
    $allocation = Allocation::factory()->create(['node_id' => $node->id]);
    $cargo = Cargo::factory()->create();
    $server = Server::factory()->create([
        'node_id' => $node->id,
        'allocation_id' => $allocation->id,
        'cargo_id' => $cargo->id,
        'user_id' => $admin->id,
    ]);
    $backup = Backup::query()->create([
        'server_id' => $server->id,
        'uuid' => '550e8400-e29b-41d4-a716-446655440011',
        'name' => 'daily',
        'status' => 'completed',
    ]);

    actingAs($admin);

    get("/server/{$server->id}/backups/{$backup->id}/download")
        ->assertRedirect()
        ->assertSessionHas('warning', 'Could not download the backup from the daemon.');

    Http::assertNotSent(fn ($request) => str_contains($request->url(), '169.254.169.254'));
});

it('handles InvalidArgumentException cleanly in admin server reinstall when node fqdn is poisoned', function () {
    Http::fake();

    $admin = User::factory()->create(['is_admin' => true]);
    $location = Location::factory()->create();
    $node = Node::factory()->create([
        'location_id' => $location->id,
        'fqdn' => '169.254.169.254:80/latest/meta-data/#',
        'daemon_port' => 2800,
        'daemon_uuid' => '550e8400-e29b-41d4-a716-446655440094',
        'use_ssl' => false,
    ]);
    NodeCredential::factory()->create([
        'node_id' => $node->id,
        'daemon_callback_token' => 'callback-token',
    ]);
    $allocation = Allocation::factory()->create(['node_id' => $node->id]);
    $cargo = Cargo::factory()->create();
    $server = Server::factory()->create([
        'node_id' => $node->id,
        'allocation_id' => $allocation->id,
        'cargo_id' => $cargo->id,
        'user_id' => $admin->id,
    ]);

    actingAs($admin);

    post("/admin/servers/{$server->id}/reinstall")
        ->assertRedirect()
        ->assertSessionHas('warning', 'The node has an invalid FQDN.');

    Http::assertNothingSent();
});

it('fails closed without sending http requests in ServerTransferService when nodes have poisoned fqdns', function () {
    Http::fake();

    $location = Location::factory()->create();
    $sourceNode = Node::factory()->create([
        'location_id' => $location->id,
        'fqdn' => '169.254.169.254:80/source/#',
        'daemon_port' => 2800,
        'daemon_uuid' => '550e8400-e29b-41d4-a716-446655440093',
        'use_ssl' => false,
        'status' => 'online',
        'last_seen_at' => now(),
    ]);
    $targetNode = Node::factory()->create([
        'location_id' => $location->id,
        'fqdn' => '169.254.169.254:80/target/#',
        'daemon_port' => 2800,
        'daemon_uuid' => '550e8400-e29b-41d4-a716-446655440092',
        'use_ssl' => false,
        'status' => 'online',
        'last_seen_at' => now(),
    ]);
    NodeCredential::factory()->create([
        'node_id' => $sourceNode->id,
        'daemon_callback_token' => 'source-token',
    ]);
    NodeCredential::factory()->create([
        'node_id' => $targetNode->id,
        'daemon_callback_token' => 'target-token',
    ]);
    $sourceAllocation = Allocation::factory()->create(['node_id' => $sourceNode->id]);
    $targetAllocation = Allocation::factory()->create(['node_id' => $targetNode->id]);
    $cargo = Cargo::factory()->create();
    $user = User::factory()->create();
    $server = Server::factory()->create([
        'node_id' => $sourceNode->id,
        'allocation_id' => $sourceAllocation->id,
        'cargo_id' => $cargo->id,
        'user_id' => $user->id,
    ]);

    $transferService = app(ServerTransferService::class);

    $failedTransfer = $transferService->initiate($server, $targetNode->id, $targetAllocation->id);
    expect($failedTransfer->fresh()?->status)->toBe('failed');

    $cancelTransfer = $transferService->initiate($server, $targetNode->id, $targetAllocation->id);
    $cancelTransfer->update(['status' => 'archiving']);
    expect($transferService->cancel($cancelTransfer))->toBeTrue();

    $completeTransfer = $transferService->initiate($server, $targetNode->id, $targetAllocation->id);
    $completeTransfer->update(['status' => 'transferring']);
    $transferService->handleProgress($completeTransfer, ['transfer_status' => 'completed']);

    Http::assertNothingSent();
});
