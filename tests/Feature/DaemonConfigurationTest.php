<?php

use App\Models\Allocation;
use App\Models\Cargo;
use App\Models\Node;
use App\Models\NodeCredential;
use App\Models\Server;
use App\Models\User;
use App\Services\NodeConfigurationService;
use App\Services\PanelVersionService;
use Illuminate\Support\Env;

use function Pest\Laravel\postJson;

test('daemon can enroll with a valid token', function () {
    $node = Node::factory()->create();
    $issued = app(NodeConfigurationService::class)->issue($node);

    $response = postJson('/api/daemon/enroll', [
        'token' => $issued['token'],
        'uuid' => '550e8400-e29b-41d4-a716-446655440000',
        'version' => config('app.version'),
        'protocol_version' => config('app.protocol_version'),
        'hostname' => 'node-ams-01',
        'reported_ip' => '127.0.0.1',
        'os' => 'linux',
        'arch' => 'x86_64',
        'capabilities' => [
            'docker' => true,
            'metrics' => true,
        ],
        'docker' => [
            'version' => '28.0.1',
        ],
    ]);

    $response
        ->assertCreated()
        ->assertJsonStructure([
            'configuration' => [
                'daemon_port',
                'fqdn',
                'location_country',
                'location_name',
                'name',
                'sftp_port',
                'updated_at',
                'use_ssl',
            ],
            'daemon_callback_token',
            'daemon_secret',
            'daemon_uuid',
            'heartbeat_interval_seconds',
            'node_id',
            'panel_time',
            'panel_version',
            'protocol_version',
            'task_poll_interval_seconds',
        ]);

    expect($response->json('panel_version'))->toBe(config('app.version'));
    expect($response->json('protocol_version'))->toBe(config('app.protocol_version'));
    expect($response->json('daemon_callback_token'))->not->toBeEmpty();

    $node->refresh();

    expect($node->status)->toBe('online');
    expect($node->daemon_uuid)->toBe('550e8400-e29b-41d4-a716-446655440000');
    expect($node->daemon_version)->toBe(config('app.version'));
    expect($node->enrolled_at)->not->toBeNull();
});

test('panel assigns a new daemon uuid when default placeholder is used', function () {
    $node = Node::factory()->create();
    $issued = app(NodeConfigurationService::class)->issue($node);

    $response = postJson('/api/daemon/enroll', [
        'token' => $issued['token'],
        'uuid' => '00000000-0000-0000-0000-000000000000',
        'version' => config('app.version'),
        'protocol_version' => config('app.protocol_version'),
    ]);

    $response
        ->assertCreated()
        ->assertJsonStructure(['daemon_uuid']);

    $assignedUuid = $response->json('daemon_uuid');

    expect($assignedUuid)->not->toBe('00000000-0000-0000-0000-000000000000');

    $node->refresh();

    expect($node->daemon_uuid)->toBe($assignedUuid);
});

test('daemon cannot enroll with an invalid token', function () {
    $response = postJson('/api/daemon/enroll', [
        'token' => 'invalid-token',
        'uuid' => '550e8400-e29b-41d4-a716-446655440000',
        'version' => config('app.version'),
        'protocol_version' => config('app.protocol_version'),
    ]);

    $response
        ->assertUnprocessable()
        ->assertJson([
            'message' => 'The enrollment token is invalid.',
        ]);
});

test('daemon enrollment rejects an incompatible daemon protocol version', function () {
    $node = Node::factory()->create();
    $issued = app(NodeConfigurationService::class)->issue($node);

    $response = postJson('/api/daemon/enroll', [
        'token' => $issued['token'],
        'uuid' => '550e8400-e29b-41d4-a716-446655440000',
        'version' => config('app.version'),
        'protocol_version' => 999,
    ]);

    $response
        ->assertUnprocessable()
        ->assertJson([
            'message' => "This version of skyportd isn't compatible with Skyport panel protocol v".config('app.protocol_version').'.',
        ]);
});

test('daemon heartbeat updates last seen time', function () {
    $node = Node::factory()->create();
    $issued = app(NodeConfigurationService::class)->issue($node);

    $configuration = postJson('/api/daemon/enroll', [
        'token' => $issued['token'],
        'uuid' => '550e8400-e29b-41d4-a716-446655440000',
        'version' => config('app.version'),
        'protocol_version' => config('app.protocol_version'),
    ])->assertCreated()->json();

    $response = postJson(
        '/api/daemon/heartbeat',
        [
            'uuid' => '550e8400-e29b-41d4-a716-446655440000',
            'version' => config('app.version'),
            'protocol_version' => config('app.protocol_version'),
        ],
        ['Authorization' => 'Bearer '.$configuration['daemon_secret']],
    );

    $response
        ->assertSuccessful()
        ->assertJson([
            'ok' => true,
            'configuration' => [
                'daemon_port' => $node->daemon_port,
                'fqdn' => $node->fqdn,
                'location_country' => $node->location->country,
                'location_name' => $node->location->name,
                'name' => $node->name,
                'sftp_port' => $node->sftp_port,
                'use_ssl' => $node->use_ssl,
            ],
        ]);

    expect($response->json('configuration.updated_at'))->not->toBeNull();

    $node->refresh();

    expect($node->daemon_version)->toBe(config('app.version'));
    expect($node->last_seen_at)->not->toBeNull();
});

test('daemon heartbeat persists allowlisted system info and preserves it when omitted later', function () {
    $node = Node::factory()->create();
    $issued = app(NodeConfigurationService::class)->issue($node);

    $configuration = postJson('/api/daemon/enroll', [
        'token' => $issued['token'],
        'uuid' => '550e8400-e29b-41d4-a716-446655440000',
        'version' => config('app.version'),
        'protocol_version' => config('app.protocol_version'),
    ])->assertCreated()->json();

    postJson(
        '/api/daemon/heartbeat',
        [
            'uuid' => '550e8400-e29b-41d4-a716-446655440000',
            'version' => config('app.version'),
            'protocol_version' => config('app.protocol_version'),
            'system' => [
                'os' => 'Debian GNU/Linux 12 (bookworm)',
                'kernel_version' => '6.1.0-25-amd64',
                'arch' => 'x86_64',
                'cpu_threads' => 8,
                'memory_mb' => 16384,
                'docker_version' => '27.1.1',
                'cgroup_driver' => 'systemd',
                'cgroup_version' => '2',
                'storage_driver' => 'overlay2',
                'containers_running' => 2,
                'containers_stopped' => 0,
                'containers_total' => 2,
                'unexpected_secret' => 'should-be-ignored',
            ],
        ],
        ['Authorization' => 'Bearer '.$configuration['daemon_secret']],
    )->assertSuccessful();

    $node->refresh();
    expect($node->system_info)->toMatchArray([
        'os' => 'Debian GNU/Linux 12 (bookworm)',
        'arch' => 'x86_64',
        'cpu_threads' => 8,
        'memory_mb' => 16384,
        'docker_version' => '27.1.1',
        'containers_running' => 2,
        'containers_stopped' => 0,
        'containers_total' => 2,
    ]);
    expect($node->system_info)->not->toHaveKey('unexpected_secret');

    // Subsequent heartbeat without system keeps previously recorded system_info
    postJson(
        '/api/daemon/heartbeat',
        [
            'uuid' => '550e8400-e29b-41d4-a716-446655440000',
            'version' => config('app.version'),
            'protocol_version' => config('app.protocol_version'),
        ],
        ['Authorization' => 'Bearer '.$configuration['daemon_secret']],
    )->assertSuccessful();

    $node->refresh();
    expect($node->system_info['os'] ?? null)->toBe('Debian GNU/Linux 12 (bookworm)');

    // Invalid system field is rejected with 422
    postJson(
        '/api/daemon/heartbeat',
        [
            'uuid' => '550e8400-e29b-41d4-a716-446655440000',
            'version' => config('app.version'),
            'protocol_version' => config('app.protocol_version'),
            'system' => [
                'cpu_threads' => -5,
            ],
        ],
        ['Authorization' => 'Bearer '.$configuration['daemon_secret']],
    )->assertUnprocessable();
});

test('daemon heartbeat rejects an incompatible daemon protocol version', function () {
    $node = Node::factory()->create();
    $issued = app(NodeConfigurationService::class)->issue($node);

    $configuration = postJson('/api/daemon/enroll', [
        'token' => $issued['token'],
        'uuid' => '550e8400-e29b-41d4-a716-446655440000',
        'version' => config('app.version'),
        'protocol_version' => config('app.protocol_version'),
    ])->assertCreated()->json();

    $response = postJson(
        '/api/daemon/heartbeat',
        [
            'uuid' => '550e8400-e29b-41d4-a716-446655440000',
            'version' => config('app.version'),
            'protocol_version' => 999,
        ],
        ['Authorization' => 'Bearer '.$configuration['daemon_secret']],
    );

    $response
        ->assertUnprocessable()
        ->assertJson([
            'message' => "This version of skyportd isn't compatible with Skyport panel protocol v".config('app.protocol_version').'.',
        ]);
});

test('daemon heartbeat rejects an invalid secret', function () {
    $response = postJson(
        '/api/daemon/heartbeat',
        [
            'uuid' => '550e8400-e29b-41d4-a716-446655440000',
            'version' => config('app.version'),
            'protocol_version' => config('app.protocol_version'),
        ],
        ['Authorization' => 'Bearer invalid-secret'],
    );

    $response
        ->assertUnprocessable()
        ->assertJson([
            'message' => 'The daemon secret is invalid.',
        ]);
});

test('unauthenticated daemon api requests are rate limited per ip', function () {
    foreach (range(1, 60) as $attempt) {
        postJson(
            '/api/daemon/heartbeat',
            [
                'uuid' => '550e8400-e29b-41d4-a716-446655440000',
                'version' => config('app.version'),
                'protocol_version' => config('app.protocol_version'),
            ],
            [
                'Authorization' => 'Bearer daemon-rate-limit-test',
            ],
        )->assertUnprocessable();
    }

    postJson(
        '/api/daemon/heartbeat',
        [
            'uuid' => '550e8400-e29b-41d4-a716-446655440000',
            'version' => config('app.version'),
            'protocol_version' => config('app.protocol_version'),
        ],
        [
            'Authorization' => 'Bearer daemon-rate-limit-test',
        ],
    )->assertTooManyRequests();
});

test('daemon enrollment and heartbeat allow mismatched app versions when protocol version matches', function () {
    $node = Node::factory()->create();
    $issued = app(NodeConfigurationService::class)->issue($node);

    $configuration = postJson('/api/daemon/enroll', [
        'token' => $issued['token'],
        'uuid' => '550e8400-e29b-41d4-a716-446655440000',
        'version' => '1.0.0-alpha99',
        'protocol_version' => config('app.protocol_version'),
    ])->assertCreated()->json();

    expect($node->fresh()->daemon_version)->toBe('1.0.0-alpha99');

    postJson(
        '/api/daemon/heartbeat',
        [
            'uuid' => '550e8400-e29b-41d4-a716-446655440000',
            'version' => '1.0.0-alpha100',
            'protocol_version' => config('app.protocol_version'),
        ],
        ['Authorization' => 'Bearer '.$configuration['daemon_secret']],
    )->assertSuccessful();

    expect($node->fresh()->daemon_version)->toBe('1.0.0-alpha100');
});

test('daemon enrollment and heartbeat reject missing protocol version', function () {
    $node = Node::factory()->create();
    $issued = app(NodeConfigurationService::class)->issue($node);

    postJson('/api/daemon/enroll', [
        'token' => $issued['token'],
        'uuid' => '550e8400-e29b-41d4-a716-446655440000',
        'version' => config('app.version'),
    ])
        ->assertUnprocessable()
        ->assertJsonValidationErrors(['protocol_version']);

    postJson(
        '/api/daemon/heartbeat',
        [
            'uuid' => '550e8400-e29b-41d4-a716-446655440000',
            'version' => config('app.version'),
        ],
        ['Authorization' => 'Bearer some-secret'],
    )
        ->assertUnprocessable()
        ->assertJsonValidationErrors(['protocol_version']);
});

test('daemon server sync enforces protocol version and allows mismatched app versions', function () {
    $node = Node::factory()->create([
        'daemon_uuid' => '550e8400-e29b-41d4-a716-446655440000',
    ]);
    NodeCredential::factory()->create([
        'daemon_secret_hash' => hash('sha256', 'daemon-secret'),
        'node_id' => $node->id,
    ]);
    $server = Server::factory()->create([
        'allocation_id' => Allocation::factory()->create(['node_id' => $node->id])->id,
        'cargo_id' => Cargo::factory()->create()->id,
        'node_id' => $node->id,
        'user_id' => User::factory()->create()->id,
    ]);

    $this->getJson(
        "/api/daemon/servers/{$server->id}/sync?uuid=550e8400-e29b-41d4-a716-446655440000&version=1.0.0-alpha99&protocol_version=".config('app.protocol_version'),
        ['Authorization' => 'Bearer daemon-secret'],
    )
        ->assertSuccessful()
        ->assertJsonPath('server.id', $server->id);

    $this->getJson(
        "/api/daemon/servers/{$server->id}/sync?uuid=550e8400-e29b-41d4-a716-446655440000&version=".config('app.version').'&protocol_version=999',
        ['Authorization' => 'Bearer daemon-secret'],
    )
        ->assertUnprocessable()
        ->assertJson([
            'message' => "This version of skyportd isn't compatible with Skyport panel protocol v".config('app.protocol_version').'.',
        ]);
});

test('daemon server sync requires matching daemon uuid', function () {
    $node = Node::factory()->create([
        'daemon_uuid' => '550e8400-e29b-41d4-a716-446655440000',
    ]);
    NodeCredential::factory()->create([
        'daemon_secret_hash' => hash('sha256', 'daemon-secret'),
        'node_id' => $node->id,
    ]);
    $server = Server::factory()->create([
        'allocation_id' => Allocation::factory()->create(['node_id' => $node->id])->id,
        'cargo_id' => Cargo::factory()->create()->id,
        'node_id' => $node->id,
        'user_id' => User::factory()->create()->id,
    ]);

    $this->getJson(
        "/api/daemon/servers/{$server->id}/sync?uuid=550e8400-e29b-41d4-a716-446655440000&version=".config('app.version').'&protocol_version='.config('app.protocol_version'),
        ['Authorization' => 'Bearer daemon-secret'],
    )
        ->assertSuccessful()
        ->assertJsonPath('server.id', $server->id);

    $this->getJson(
        "/api/daemon/servers/{$server->id}/sync?uuid=550e8400-e29b-41d4-a716-446655440001&version=".config('app.version').'&protocol_version='.config('app.protocol_version'),
        ['Authorization' => 'Bearer daemon-secret'],
    )
        ->assertForbidden()
        ->assertJson([
            'message' => 'The daemon identity does not match this node.',
        ]);

    $node->forceFill(['daemon_uuid' => null])->save();

    $this->getJson(
        "/api/daemon/servers/{$server->id}/sync?uuid=550e8400-e29b-41d4-a716-446655440000&version=".config('app.version').'&protocol_version='.config('app.protocol_version'),
        ['Authorization' => 'Bearer daemon-secret'],
    )
        ->assertForbidden()
        ->assertJson([
            'message' => 'The daemon identity does not match this node.',
        ]);
});

test('app version config falls back to composer.json version when APP_VERSION is unset', function () {
    $composer = json_decode((string) file_get_contents(base_path('composer.json')), true);
    $repository = Env::getRepository();
    $previous = $repository->get('APP_VERSION');

    $repository->clear('APP_VERSION');

    try {
        $appConfig = require base_path('config/app.php');

        expect($appConfig['version'])->toBe($composer['version']);
        expect($appConfig['protocol_version'])->toBe(3)->toBe(PanelVersionService::PROTOCOL_VERSION);
    } finally {
        if ($previous !== null) {
            $repository->set('APP_VERSION', $previous);
        }
    }
});
