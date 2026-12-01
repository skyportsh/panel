<?php

use App\Models\Allocation;
use App\Models\Cargo;
use App\Models\Location;
use App\Models\Node;
use App\Models\NodeCredential;
use App\Models\Server;
use App\Models\ServerUser;
use App\Models\User;
use Illuminate\Support\Facades\RateLimiter;

use function Pest\Laravel\postJson;

function sftpAuthDependencies(): array
{
    $location = Location::factory()->create();
    $node = Node::factory()->create([
        'daemon_port' => 2800,
        'fqdn' => 'node.example.com',
        'location_id' => $location->id,
        'sftp_port' => 2022,
    ]);
    $cargo = Cargo::factory()->create();

    NodeCredential::factory()->create([
        'daemon_secret_hash' => hash('sha256', 'sftp-daemon-secret'),
        'daemon_secret_issued_at' => now(),
        'node_id' => $node->id,
    ]);

    $user = User::factory()->create([
        'email' => 'player@example.com',
        'password' => bcrypt('secret123'),
    ]);

    $server = Server::factory()->create([
        'allocation_id' => Allocation::factory()->create(['node_id' => $node->id])->id,
        'cargo_id' => $cargo->id,
        'node_id' => $node->id,
        'user_id' => $user->id,
    ]);

    return [
        'node' => $node,
        'server' => $server,
        'user' => $user,
    ];
}

test('valid owner credentials return server info', function () {
    $deps = sftpAuthDependencies();

    postJson('/api/daemon/sftp/auth', [
        'username' => "player@example.com.{$deps['server']->id}",
        'password' => 'secret123',
    ], [
        'Authorization' => 'Bearer sftp-daemon-secret',
    ])
        ->assertOk()
        ->assertJson([
            'server_id' => $deps['server']->id,
            'user_id' => $deps['user']->id,
            'permissions' => ['*'],
        ]);
});

test('subuser with files permission gets their permissions', function () {
    $deps = sftpAuthDependencies();
    $subuser = User::factory()->create([
        'email' => 'sub@example.com',
        'password' => bcrypt('subpass'),
    ]);

    ServerUser::factory()->create([
        'server_id' => $deps['server']->id,
        'user_id' => $subuser->id,
        'permissions' => ['console', 'files'],
    ]);

    postJson('/api/daemon/sftp/auth', [
        'username' => "sub@example.com.{$deps['server']->id}",
        'password' => 'subpass',
    ], [
        'Authorization' => 'Bearer sftp-daemon-secret',
    ])
        ->assertOk()
        ->assertJson([
            'server_id' => $deps['server']->id,
            'user_id' => $subuser->id,
            'permissions' => [
                ServerUser::PERMISSION_FILE_READ,
                ServerUser::PERMISSION_FILE_CREATE,
                ServerUser::PERMISSION_FILE_UPDATE,
                ServerUser::PERMISSION_FILE_DELETE,
                ServerUser::PERMISSION_FILE_SFTP,
            ],
        ]);
});

test('subuser without files permission is rejected', function () {
    $deps = sftpAuthDependencies();
    $subuser = User::factory()->create([
        'email' => 'nofiles@example.com',
        'password' => bcrypt('subpass'),
    ]);

    ServerUser::factory()->create([
        'server_id' => $deps['server']->id,
        'user_id' => $subuser->id,
        'permissions' => ['console', 'power'],
    ]);

    postJson('/api/daemon/sftp/auth', [
        'username' => "nofiles@example.com.{$deps['server']->id}",
        'password' => 'subpass',
    ], [
        'Authorization' => 'Bearer sftp-daemon-secret',
    ])->assertForbidden();
});

test('wrong password is rejected', function () {
    $deps = sftpAuthDependencies();

    postJson('/api/daemon/sftp/auth', [
        'username' => "player@example.com.{$deps['server']->id}",
        'password' => 'wrongpassword',
    ], [
        'Authorization' => 'Bearer sftp-daemon-secret',
    ])->assertForbidden();
});

test('missing daemon token is rejected', function () {
    $deps = sftpAuthDependencies();

    postJson('/api/daemon/sftp/auth', [
        'username' => "player@example.com.{$deps['server']->id}",
        'password' => 'secret123',
    ])->assertUnauthorized();
});

test('user without access is rejected', function () {
    $deps = sftpAuthDependencies();
    $stranger = User::factory()->create([
        'email' => 'stranger@example.com',
        'password' => bcrypt('strangerpw'),
    ]);

    postJson('/api/daemon/sftp/auth', [
        'username' => "stranger@example.com.{$deps['server']->id}",
        'password' => 'strangerpw',
    ], [
        'Authorization' => 'Bearer sftp-daemon-secret',
    ])->assertForbidden();
});

test('invalid username format is rejected', function () {
    sftpAuthDependencies();

    postJson('/api/daemon/sftp/auth', [
        'username' => 'nodotshere',
        'password' => 'secret123',
    ], [
        'Authorization' => 'Bearer sftp-daemon-secret',
    ])->assertForbidden();
});

test('suspended server owner is rejected', function () {
    $deps = sftpAuthDependencies();
    $deps['user']->update(['suspended_at' => now()]);

    postJson('/api/daemon/sftp/auth', [
        'username' => "player@example.com.{$deps['server']->id}",
        'password' => 'secret123',
    ], [
        'Authorization' => 'Bearer sftp-daemon-secret',
    ])
        ->assertForbidden()
        ->assertJson([
            'message' => 'Invalid credentials.',
        ]);
});

test('suspended subuser with files permission is rejected', function () {
    $deps = sftpAuthDependencies();
    $subuser = User::factory()->create([
        'email' => 'suspended-sub@example.com',
        'password' => bcrypt('subpass'),
        'suspended_at' => now(),
    ]);

    ServerUser::factory()->create([
        'server_id' => $deps['server']->id,
        'user_id' => $subuser->id,
        'permissions' => ['console', 'files'],
    ]);

    postJson('/api/daemon/sftp/auth', [
        'username' => "suspended-sub@example.com.{$deps['server']->id}",
        'password' => 'subpass',
    ], [
        'Authorization' => 'Bearer sftp-daemon-secret',
    ])
        ->assertForbidden()
        ->assertJson([
            'message' => 'Invalid credentials.',
        ]);
});

test('suspended admin is rejected', function () {
    $deps = sftpAuthDependencies();
    User::factory()->create([
        'email' => 'suspended-admin@example.com',
        'password' => bcrypt('adminpass'),
        'is_admin' => true,
        'suspended_at' => now(),
    ]);

    postJson('/api/daemon/sftp/auth', [
        'username' => "suspended-admin@example.com.{$deps['server']->id}",
        'password' => 'adminpass',
    ], [
        'Authorization' => 'Bearer sftp-daemon-secret',
    ])
        ->assertForbidden()
        ->assertJson([
            'message' => 'Invalid credentials.',
        ]);
});

test('active admin returns wildcard permissions', function () {
    $deps = sftpAuthDependencies();
    $admin = User::factory()->create([
        'email' => 'admin@example.com',
        'password' => bcrypt('adminpass'),
        'is_admin' => true,
    ]);

    postJson('/api/daemon/sftp/auth', [
        'username' => "admin@example.com.{$deps['server']->id}",
        'password' => 'adminpass',
    ], [
        'Authorization' => 'Bearer sftp-daemon-secret',
    ])
        ->assertOk()
        ->assertJson([
            'server_id' => $deps['server']->id,
            'user_id' => $admin->id,
            'permissions' => ['*'],
        ]);
});

test('suspended user with wrong password receives invalid credentials message', function () {
    $deps = sftpAuthDependencies();
    $deps['user']->update(['suspended_at' => now()]);

    postJson('/api/daemon/sftp/auth', [
        'username' => "player@example.com.{$deps['server']->id}",
        'password' => 'wrongpassword',
    ], [
        'Authorization' => 'Bearer sftp-daemon-secret',
    ])
        ->assertForbidden()
        ->assertJson([
            'message' => 'Invalid credentials.',
        ]);
});

test('per-account rate limit blocks after 5 failed attempts even with valid password', function () {
    $deps = sftpAuthDependencies();

    for ($i = 0; $i < 5; $i++) {
        postJson('/api/daemon/sftp/auth', [
            'username' => "player@example.com.{$deps['server']->id}",
            'password' => 'wrongpassword',
        ], [
            'Authorization' => 'Bearer sftp-daemon-secret',
        ])->assertForbidden();
    }

    $response = postJson('/api/daemon/sftp/auth', [
        'username' => "player@example.com.{$deps['server']->id}",
        'password' => 'secret123',
    ], [
        'Authorization' => 'Bearer sftp-daemon-secret',
    ]);

    $response
        ->assertTooManyRequests()
        ->assertHeader('Retry-After')
        ->assertJson([
            'message' => 'Too many authentication attempts. Please try again later.',
        ]);

    expect((int) $response->headers->get('Retry-After'))->toBeGreaterThan(0);
});

test('per-account rate limit cannot be bypassed via server id rotation or email case variations', function () {
    $deps = sftpAuthDependencies();

    $variants = [
        "player@example.com.{$deps['server']->id}",
        'PLAYER@EXAMPLE.COM.999',
        'Player@Example.Com.1234',
        ' player@example.com .42',
        'pLaYeR@eXaMpLe.CoM.777',
    ];

    foreach ($variants as $username) {
        postJson('/api/daemon/sftp/auth', [
            'username' => $username,
            'password' => 'wrongpassword',
        ], [
            'Authorization' => 'Bearer sftp-daemon-secret',
        ])->assertForbidden();
    }

    postJson('/api/daemon/sftp/auth', [
        'username' => "player@example.com.{$deps['server']->id}",
        'password' => 'secret123',
    ], [
        'Authorization' => 'Bearer sftp-daemon-secret',
    ])->assertTooManyRequests();
});

test('rate limiting one account does not block other accounts on the same node', function () {
    $deps = sftpAuthDependencies();

    $otherUser = User::factory()->create([
        'email' => 'other@example.com',
        'password' => bcrypt('otherpass'),
    ]);

    ServerUser::factory()->create([
        'server_id' => $deps['server']->id,
        'user_id' => $otherUser->id,
        'permissions' => ['files'],
    ]);

    for ($i = 0; $i < 5; $i++) {
        postJson('/api/daemon/sftp/auth', [
            'username' => "player@example.com.{$deps['server']->id}",
            'password' => 'wrongpassword',
        ], [
            'Authorization' => 'Bearer sftp-daemon-secret',
        ])->assertForbidden();
    }

    postJson('/api/daemon/sftp/auth', [
        'username' => "other@example.com.{$deps['server']->id}",
        'password' => 'otherpass',
    ], [
        'Authorization' => 'Bearer sftp-daemon-secret',
    ])->assertOk();
});

test('successful authentication clears prior failed attempts and allows concurrent sessions', function () {
    $deps = sftpAuthDependencies();

    for ($i = 0; $i < 4; $i++) {
        postJson('/api/daemon/sftp/auth', [
            'username' => "player@example.com.{$deps['server']->id}",
            'password' => 'wrongpassword',
        ], [
            'Authorization' => 'Bearer sftp-daemon-secret',
        ])->assertForbidden();
    }

    // Multiple consecutive valid logins (e.g. parallel SFTP client connections) succeed and clear failures
    for ($i = 0; $i < 6; $i++) {
        postJson('/api/daemon/sftp/auth', [
            'username' => "player@example.com.{$deps['server']->id}",
            'password' => 'secret123',
        ], [
            'Authorization' => 'Bearer sftp-daemon-secret',
        ])->assertOk();
    }

    // Prior failures were cleared so a fresh failure is still 403, not 429
    postJson('/api/daemon/sftp/auth', [
        'username' => "player@example.com.{$deps['server']->id}",
        'password' => 'wrongpassword',
    ], [
        'Authorization' => 'Bearer sftp-daemon-secret',
    ])->assertForbidden();
});

test('invalid daemon secret does not increment per-account rate limit', function () {
    $deps = sftpAuthDependencies();

    for ($i = 0; $i < 6; $i++) {
        postJson('/api/daemon/sftp/auth', [
            'username' => "player@example.com.{$deps['server']->id}",
            'password' => 'wrongpassword',
        ], [
            'Authorization' => 'Bearer wrong-daemon-secret',
        ])->assertUnauthorized();
    }

    postJson('/api/daemon/sftp/auth', [
        'username' => "player@example.com.{$deps['server']->id}",
        'password' => 'secret123',
    ], [
        'Authorization' => 'Bearer sftp-daemon-secret',
    ])->assertOk();
});

test('per-account rate limit resets after decay window expires', function () {
    $deps = sftpAuthDependencies();

    for ($i = 0; $i < 5; $i++) {
        postJson('/api/daemon/sftp/auth', [
            'username' => "player@example.com.{$deps['server']->id}",
            'password' => 'wrongpassword',
        ], [
            'Authorization' => 'Bearer sftp-daemon-secret',
        ])->assertForbidden();
    }

    postJson('/api/daemon/sftp/auth', [
        'username' => "player@example.com.{$deps['server']->id}",
        'password' => 'secret123',
    ], [
        'Authorization' => 'Bearer sftp-daemon-secret',
    ])->assertTooManyRequests();

    $this->travel(61)->seconds();

    postJson('/api/daemon/sftp/auth', [
        'username' => "player@example.com.{$deps['server']->id}",
        'password' => 'secret123',
    ], [
        'Authorization' => 'Bearer sftp-daemon-secret',
    ])->assertOk();
});

test('unicode zero-width characters in email cannot match account or bypass rate limit', function () {
    $deps = sftpAuthDependencies();

    postJson('/api/daemon/sftp/auth', [
        'username' => "p\u{200B}layer@example.com.{$deps['server']->id}",
        'password' => 'secret123',
    ], [
        'Authorization' => 'Bearer sftp-daemon-secret',
    ])->assertForbidden();
});

test('user-id rate limit bucket blocks authentication as defense in depth', function () {
    $deps = sftpAuthDependencies();

    $userKey = "sftp-auth|user:{$deps['user']->id}";

    for ($i = 0; $i < 5; $i++) {
        RateLimiter::hit($userKey, 60);
    }

    postJson('/api/daemon/sftp/auth', [
        'username' => "player@example.com.{$deps['server']->id}",
        'password' => 'secret123',
    ], [
        'Authorization' => 'Bearer sftp-daemon-secret',
    ])
        ->assertTooManyRequests()
        ->assertHeader('Retry-After');
});

test('subuser with file.sftp permission can authenticate while file.read alone is rejected', function () {
    $deps = sftpAuthDependencies();
    $sftpSubuser = User::factory()->create([
        'email' => 'sftp-only@example.com',
        'password' => bcrypt('subpass'),
    ]);
    $webOnlySubuser = User::factory()->create([
        'email' => 'web-only@example.com',
        'password' => bcrypt('subpass'),
    ]);

    ServerUser::factory()->create([
        'server_id' => $deps['server']->id,
        'user_id' => $sftpSubuser->id,
        'permissions' => [ServerUser::PERMISSION_FILE_SFTP],
    ]);

    ServerUser::factory()->create([
        'server_id' => $deps['server']->id,
        'user_id' => $webOnlySubuser->id,
        'permissions' => [ServerUser::PERMISSION_FILE_READ],
    ]);

    postJson('/api/daemon/sftp/auth', [
        'username' => "sftp-only@example.com.{$deps['server']->id}",
        'password' => 'subpass',
    ], [
        'Authorization' => 'Bearer sftp-daemon-secret',
    ])
        ->assertOk()
        ->assertJson([
            'server_id' => $deps['server']->id,
            'user_id' => $sftpSubuser->id,
            'permissions' => [ServerUser::PERMISSION_FILE_SFTP],
        ]);

    postJson('/api/daemon/sftp/auth', [
        'username' => "web-only@example.com.{$deps['server']->id}",
        'password' => 'subpass',
    ], [
        'Authorization' => 'Bearer sftp-daemon-secret',
    ])->assertForbidden();
});

test('daemon_callback_token is not accepted as an sftp auth bearer', function () {
    $deps = sftpAuthDependencies();
    $deps['node']->credential->update([
        'daemon_callback_token' => 'legacy-callback-token',
    ]);

    postJson('/api/daemon/sftp/auth', [
        'username' => "player@example.com.{$deps['server']->id}",
        'password' => 'secret123',
    ], [
        'Authorization' => 'Bearer legacy-callback-token',
    ])->assertUnauthorized();
});

test('daemon rate limiter keys unauthenticated requests by ip so random bearers share a bucket', function () {
    sftpAuthDependencies();

    for ($i = 0; $i < 60; $i++) {
        postJson('/api/daemon/sftp/auth', [
            'username' => 'x@example.com.1',
            'password' => 'x',
        ], [
            'Authorization' => 'Bearer random-'.$i,
        ])->assertUnauthorized();
    }

    postJson('/api/daemon/sftp/auth', [
        'username' => 'x@example.com.1',
        'password' => 'x',
    ], [
        'Authorization' => 'Bearer random-final',
    ])->assertTooManyRequests();
});

test('daemon rate limiter keys authenticated requests by node', function () {
    $deps = sftpAuthDependencies();

    for ($i = 0; $i < 60; $i++) {
        postJson('/api/daemon/sftp/auth', [
            'username' => 'x@example.com.1',
            'password' => 'x',
        ], [
            'Authorization' => 'Bearer random-'.$i,
        ])->assertUnauthorized();
    }

    postJson('/api/daemon/sftp/auth', [
        'username' => "player@example.com.{$deps['server']->id}",
        'password' => 'secret123',
    ], [
        'Authorization' => 'Bearer sftp-daemon-secret',
    ])->assertOk();
});

test('subuser sftp permissions never include legacy umbrella or non-file keys', function () {
    $deps = sftpAuthDependencies();
    $subuser = User::factory()->create([
        'email' => 'granular@example.com',
        'password' => bcrypt('subpass'),
    ]);

    ServerUser::factory()->create([
        'server_id' => $deps['server']->id,
        'user_id' => $subuser->id,
        'permissions' => ['files', 'power', ServerUser::PERMISSION_CONTROL_CONSOLE],
    ]);

    $permissions = postJson('/api/daemon/sftp/auth', [
        'username' => "granular@example.com.{$deps['server']->id}",
        'password' => 'subpass',
    ], [
        'Authorization' => 'Bearer sftp-daemon-secret',
    ])->assertOk()->json('permissions');

    expect($permissions)->toEqualCanonicalizing([
        ServerUser::PERMISSION_FILE_READ,
        ServerUser::PERMISSION_FILE_CREATE,
        ServerUser::PERMISSION_FILE_UPDATE,
        ServerUser::PERMISSION_FILE_DELETE,
        ServerUser::PERMISSION_FILE_SFTP,
    ]);
});

test('node cannot use sftp auth as a password oracle for servers on other nodes', function () {
    $deps = sftpAuthDependencies();
    $otherNode = Node::factory()->create([
        'location_id' => $deps['node']->location_id,
        'fqdn' => 'other-node.example.com',
    ]);
    $foreignServer = Server::factory()->create([
        'allocation_id' => Allocation::factory()->create(['node_id' => $otherNode->id])->id,
        'cargo_id' => $deps['server']->cargo_id,
        'node_id' => $otherNode->id,
        'user_id' => $deps['user']->id,
    ]);

    $correctPassword = postJson('/api/daemon/sftp/auth', [
        'username' => "player@example.com.{$foreignServer->id}",
        'password' => 'secret123',
    ], [
        'Authorization' => 'Bearer sftp-daemon-secret',
    ])->assertForbidden();

    $wrongPassword = postJson('/api/daemon/sftp/auth', [
        'username' => "player@example.com.{$foreignServer->id}",
        'password' => 'wrongpassword',
    ], [
        'Authorization' => 'Bearer sftp-daemon-secret',
    ])->assertForbidden();

    expect($correctPassword->getContent())->toBe($wrongPassword->getContent());
});

test('every sftp auth failure returns an identical response body', function () {
    $deps = sftpAuthDependencies();
    $stranger = User::factory()->create([
        'email' => 'stranger@example.com',
        'password' => bcrypt('strangerpw'),
    ]);
    $suspended = User::factory()->create([
        'email' => 'frozen@example.com',
        'password' => bcrypt('frozenpw'),
        'suspended_at' => now(),
        'is_admin' => true,
    ]);

    $attempts = [
        ['nodotshere', 'secret123'],
        ["player@example.com.{$deps['server']->id}", 'wrongpassword'],
        ["missing@example.com.{$deps['server']->id}", 'secret123'],
        ['player@example.com.999999', 'secret123'],
        ["stranger@example.com.{$deps['server']->id}", 'strangerpw'],
        ["frozen@example.com.{$deps['server']->id}", 'frozenpw'],
    ];

    $bodies = collect($attempts)->map(fn (array $attempt): string => postJson('/api/daemon/sftp/auth', [
        'username' => $attempt[0],
        'password' => $attempt[1],
    ], [
        'Authorization' => 'Bearer sftp-daemon-secret',
    ])->assertForbidden()->getContent())->unique();

    expect($bodies)->toHaveCount(1)
        ->and(json_decode($bodies->first(), true))->toBe(['message' => 'Invalid credentials.']);
});

test('per node and source ip rate limit blocks credential spraying across accounts', function () {
    $deps = sftpAuthDependencies();

    for ($i = 0; $i < 20; $i++) {
        postJson('/api/daemon/sftp/auth', [
            'username' => "spray{$i}@example.com.{$deps['server']->id}",
            'password' => 'guess',
            'remote_ip' => '203.0.113.9',
        ], [
            'Authorization' => 'Bearer sftp-daemon-secret',
        ])->assertForbidden();
    }

    postJson('/api/daemon/sftp/auth', [
        'username' => "player@example.com.{$deps['server']->id}",
        'password' => 'secret123',
        'remote_ip' => '203.0.113.9',
    ], [
        'Authorization' => 'Bearer sftp-daemon-secret',
    ])->assertTooManyRequests()->assertHeader('Retry-After');

    postJson('/api/daemon/sftp/auth', [
        'username' => "player@example.com.{$deps['server']->id}",
        'password' => 'secret123',
        'remote_ip' => '198.51.100.7',
    ], [
        'Authorization' => 'Bearer sftp-daemon-secret',
    ])->assertOk();
});

test('per node and username rate limit is enforced', function () {
    $deps = sftpAuthDependencies();
    $key = "sftp-auth|node:{$deps['node']->id}|username:player@example.com.{$deps['server']->id}";

    for ($i = 0; $i < 5; $i++) {
        RateLimiter::hit($key, 60);
    }

    postJson('/api/daemon/sftp/auth', [
        'username' => "player@example.com.{$deps['server']->id}",
        'password' => 'secret123',
    ], [
        'Authorization' => 'Bearer sftp-daemon-secret',
    ])->assertTooManyRequests();
});
