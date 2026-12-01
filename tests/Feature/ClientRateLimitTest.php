<?php

use App\Models\Allocation;
use App\Models\Cargo;
use App\Models\Location;
use App\Models\Node;
use App\Models\NodeCredential;
use App\Models\Server;
use App\Models\User;
use Illuminate\Cache\RateLimiting\Unlimited;
use Illuminate\Http\Request;
use Illuminate\Support\Facades\Http;
use Illuminate\Support\Facades\RateLimiter;

use function Pest\Laravel\actingAs;
use function Pest\Laravel\postJson;

function clientRateLimitServer(): Server
{
    $node = Node::factory()->create([
        'location_id' => Location::factory()->create()->id,
        'fqdn' => 'node.example.com',
        'daemon_port' => 2800,
        'daemon_uuid' => 'node-uuid-rate',
        'use_ssl' => true,
    ]);
    NodeCredential::factory()->create([
        'node_id' => $node->id,
        'daemon_callback_token' => 'callback-token',
    ]);

    return Server::factory()->create([
        'allocation_id' => Allocation::factory()->create(['node_id' => $node->id])->id,
        'cargo_id' => Cargo::factory()->create()->id,
        'node_id' => $node->id,
        'status' => 'offline',
        'user_id' => User::factory()->create()->id,
    ]);
}

test('web power route is throttled per user', function () {
    Http::fake();
    $server = clientRateLimitServer();

    actingAs($server->user);

    for ($i = 0; $i < 30; $i++) {
        expect(postJson("/api/client/servers/{$server->id}/power", ['signal' => 'kill'])->status())->not->toBe(429);
    }

    postJson("/api/client/servers/{$server->id}/power", ['signal' => 'kill'])->assertTooManyRequests();

    actingAs(User::factory()->create(['is_admin' => true]));

    expect(postJson("/api/client/servers/{$server->id}/power", ['signal' => 'kill'])->status())->not->toBe(429);
});

test('web archive route is throttled per user', function () {
    Http::fake(['*' => Http::response(['message' => 'ok'])]);
    $server = clientRateLimitServer();

    actingAs($server->user);

    for ($i = 0; $i < 10; $i++) {
        postJson("/api/client/servers/{$server->id}/files/archive", [
            'name' => "a{$i}.zip",
            'path' => '',
            'paths' => ['plugins'],
        ])->assertOk();
    }

    postJson("/api/client/servers/{$server->id}/files/archive", [
        'name' => 'last.zip',
        'path' => '',
        'paths' => ['plugins'],
    ])->assertTooManyRequests();
});

test('general client mutation limiter never throttles read requests', function () {
    $user = User::factory()->create();
    $limiter = RateLimiter::limiter('client-mutations');

    $get = Request::create('/server/1/files', 'GET');
    $get->setUserResolver(fn () => $user);

    $post = Request::create('/server/1/firewall', 'POST');
    $post->setUserResolver(fn () => $user);

    expect($limiter($get))->toBeInstanceOf(Unlimited::class)
        ->and($limiter($post)->maxAttempts)->toBe(120)
        ->and($limiter($post)->key)->toBe("client-mutations:{$user->id}");
});
