<?php

use App\Models\Node;
use App\Models\User;
use App\Services\AppSettingsService;
use App\Services\TelemetryService;
use Illuminate\Http\Client\Request;
use Illuminate\Support\Facades\Artisan;
use Illuminate\Support\Facades\File;
use Illuminate\Support\Facades\Http;

beforeEach(function (): void {
    config()->set('telemetry.enabled', true);
    config()->set('telemetry.endpoint', 'https://telemetry.skyport.dev/v1/report');
});

it('does not hardcode any static bearer token in TelemetryService source', function (): void {
    $source = File::get(app_path('Services/TelemetryService.php'));

    expect($source)
        ->not->toContain('TELEMETRY_API_KEY')
        ->not->toContain('withToken')
        ->not->toMatch('/[a-f0-9]{64}/i');
});

it('sends public telemetry without an Authorization header by default', function (): void {
    Http::fake([
        'https://telemetry.skyport.dev/v1/report' => Http::response(['ok' => true], 201),
    ]);

    $service = app(TelemetryService::class);

    expect($service->isConfigured())->toBeTrue()
        ->and($service->reportInstall())->toBeTrue();

    Http::assertSent(function (Request $request): bool {
        return $request->url() === 'https://telemetry.skyport.dev/v1/report'
            && ! $request->hasHeader('Authorization');
    });
});

it('rejects non-HTTPS non-loopback and credentialed telemetry endpoints', function (string $endpoint): void {
    Http::fake();
    config()->set('telemetry.endpoint', $endpoint);

    $service = app(TelemetryService::class);

    expect($service->isConfigured())->toBeFalse()
        ->and($service->reportInstall())->toBeFalse();

    Http::assertNothingSent();
})->with([
    'plain http remote' => 'http://telemetry.skyport.dev/v1/report',
    'userinfo in endpoint' => 'https://user:pass@telemetry.skyport.dev/v1/report',
    'query string in endpoint' => 'https://telemetry.skyport.dev/v1/report?key=123',
    'fragment in endpoint' => 'https://telemetry.skyport.dev/v1/report#frag',
    'javascript scheme' => 'javascript://telemetry.skyport.dev/%0aalert(1)',
]);

it('skips reportInstall when APP_KEY is empty', function (): void {
    Http::fake();
    config()->set('app.key', '');

    $service = app(TelemetryService::class);

    expect($service->reportInstall())->toBeFalse();
    Http::assertNothingSent();
});

it('allows loopback HTTP endpoints and disables redirects via allow_redirects=false', function (): void {
    $capturedOptions = null;

    Http::fake(function (Request $request, array $options) use (&$capturedOptions) {
        $capturedOptions = $options;

        return Http::response('', 302, ['Location' => 'https://evil.example/steal']);
    });
    config()->set('telemetry.endpoint', 'http://127.0.0.1:3000/v1/report');

    $service = app(TelemetryService::class);

    expect($service->isConfigured())->toBeTrue()
        ->and($service->reportInstall())->toBeFalse()
        ->and($capturedOptions)->toBeArray()
        ->and($capturedOptions['allow_redirects'] ?? null)->toBeFalse();

    Http::assertSentCount(1);
    Http::assertSent(fn (Request $request): bool => $request->url() === 'http://127.0.0.1:3000/v1/report'
        && ! $request->hasHeader('Authorization'));
    Http::assertNotSent(fn (Request $request): bool => str_contains($request->url(), 'evil.example'));
});

it('does not retry 429 rate-limited responses', function (): void {
    Http::fake([
        'https://telemetry.skyport.dev/v1/report' => Http::response(['error' => 'Too many requests'], 429),
    ]);

    $service = app(TelemetryService::class);

    expect($service->reportInstall())->toBeFalse();
    Http::assertSentCount(1);
});

it('sanitizes all sensitive data in reportHeartbeat and re-aggregates collapsed duplicates', function (): void {
    Http::fake([
        'https://telemetry.skyport.dev/v1/report' => Http::response(['ok' => true], 201),
    ]);

    $service = app(TelemetryService::class);

    $sent = $service->reportHeartbeat([
        [
            'type' => 'error',
            'message' => "SQLSTATE[28000] Access denied for user alice@example.com from 192.168.1.42 at /var/www/panel/app/Http/Controllers/AuthController.php (Connection: mysql, SQL: select * from users\nwhere password = 's3cr3t') {\"userId\":99,\"exception\":\"[object] (QueryException)\"}",
            'count' => 2,
        ],
        [
            'type' => 'error',
            'message' => "SQLSTATE[28000] Access denied for user bob@corp.org from 10.0.0.8 at /home/deploy/panel/app/Http/Controllers/UserController.php (Connection: mysql, SQL: select * from users\nwhere password = 'other') {\"userId\":100,\"exception\":\"[object] (QueryException)\"}",
            'count' => 3,
        ],
        [
            'type' => 'critical',
            'message' => 'Upstream failed at 14:22:09 with access_token=tok_abc db_password="mypass" "secret":"jsecret" sk_live_51AbCdEf123456 ghp_1234567890abcdefghij1234567890 AKIAIOSFODNN7EXAMPLE https://admin:p@ssword@api.internal.local/cb#access_token=fragsecret redis://cache.local:6379?auth=redissecret APP_KEY=base64:ZmFrZWtleTEyMzQ1Njc4OTA= key=deadbeefdeadbeefdeadbeefdeadbeef at C:\\Users\\admin\\panel\\.env from 2001:db8:: and ::ffff:192.0.2.1',
            'count' => 1,
        ],
    ]);

    expect($sent)->toBeTrue();

    $recorded = Http::recorded();
    expect($recorded)->toHaveCount(1);

    /** @var Request $request */
    $request = $recorded[0][0];
    $errors = $request['errors'] ?? [];

    expect($errors)->toHaveCount(2);

    $first = $errors[0];
    $second = $errors[1];
    $serialized = json_encode($errors, JSON_THROW_ON_ERROR);

    foreach ([
        'alice@example.com',
        'bob@corp.org',
        '192.168.1.42',
        '10.0.0.8',
        '2001:db8::',
        '192.0.2.1',
        '/var/www/panel',
        '/home/deploy/panel',
        'C:\\Users\\admin',
        's3cr3t',
        'userId',
        'tok_abc',
        'mypass',
        'jsecret',
        'sk_live_51AbCdEf123456',
        'ghp_1234567890abcdefghij1234567890',
        'AKIAIOSFODNN7EXAMPLE',
        'p@ssword',
        'fragsecret',
        'redissecret',
        'ZmFrZWtleTEyMzQ1Njc4OTA=',
        'deadbeefdeadbeefdeadbeefdeadbeef',
    ] as $forbidden) {
        expect($serialized)->not->toContain($forbidden);
    }

    expect($first['count'])->toBe(5)
        ->and($first['message'])->toContain('[email]', '[ip]', '[path]', '(SQL: [redacted])')
        ->and($second['message'])->toContain('14:22:09', '[redacted]', '[credentials]@', '[path]', '[ip]');
});

it('redacts raw SQL driver errors, PEM private keys, and is idempotent across repeated passes', function (): void {
    $service = app(TelemetryService::class);

    $raw = "Duplicate entry 'alice@example.com' for key 'users_email' Key (email)=(bob@example.com) SELECT * FROM users WHERE token='secret123' -----BEGIN RSA PRIVATE KEY-----\nMIIEowIBAAKCAQEA\n-----END RSA PRIVATE KEY-----";

    $once = $service->sanitizeErrorMessage($raw);
    $twice = $service->sanitizeErrorMessage($once);
    $thrice = $service->sanitizeErrorMessage($twice);

    expect($once)
        ->not->toContain('alice@example.com')
        ->not->toContain('bob@example.com')
        ->not->toContain('secret123')
        ->not->toContain('MIIEowIBAAKCAQEA')
        ->and($twice)->toBe($once)
        ->and($thrice)->toBe($once);

    $kv = $service->sanitizeErrorMessage('Failed with access_token=abc123 and Bearer mytoken123');
    expect($service->sanitizeErrorMessage($kv))->toBe($kv)
        ->and($kv)->not->toContain('[redacted]]');
});

it('redacts compressed IPv6 addresses, truncated quoted secrets, and escaped quotes', function (): void {
    $service = app(TelemetryService::class);

    $ipv6 = $service->sanitizeErrorMessage(
        'At 14:22:09 failed on fe80::1ff:fe23:4567:890a, 2001:db8:85a3::8a2e:370:7334 and [2001:db8::1:2]:8080',
    );
    expect($ipv6)
        ->toContain('14:22:09', '[ip]')
        ->not->toContain('fe80')
        ->not->toContain('8a2e')
        ->not->toContain('2001:db8');

    $truncated = $service->sanitizeErrorMessage('Auth failed password="my_super_secret_pass');
    expect($truncated)
        ->toContain('password=[redacted]')
        ->not->toContain('my_super_secret_pass');

    $escaped = $service->sanitizeErrorMessage('Payload "password":"abc\\"leaked_tail" done');
    expect($escaped)
        ->toContain('password:[redacted]')
        ->not->toContain('abc')
        ->not->toContain('leaked_tail');

    $suffixed = $service->sanitizeErrorMessage(
        'Leak secret_key=my_super_secret_123 password_confirmation=MyRealPass99 jwt_secret_key=topsecretval password_hash=$2y$10$abcdef',
    );
    expect($suffixed)
        ->toContain('secret_key=[redacted]', 'password_confirmation=[redacted]', 'jwt_secret_key=[redacted]', 'password_hash=[redacted]')
        ->not->toContain('my_super_secret_123')
        ->not->toContain('MyRealPass99')
        ->not->toContain('topsecretval')
        ->not->toContain('$2y$10$abcdef');
});

it('does not send an HTTP request from reportError when sanitization strips the entire message', function (): void {
    Http::fake();

    $service = app(TelemetryService::class);

    expect($service->reportError('error', '{"userId":42,"foo":"bar"}'))->toBeFalse()
        ->and($service->reportError('error', '   {"userId":42}'))->toBeFalse();
    Http::assertNothingSent();
});

it('redacts non-Bearer auth schemes, multi-value Cookie headers, 5-part JWEs, unsigned JWTs, and normalizes error type casing', function (): void {
    Http::fake([
        'https://telemetry.skyport.dev/v1/report' => Http::response(['ok' => true], 201),
    ]);

    $service = app(TelemetryService::class);

    $authMsg = $service->sanitizeErrorMessage(
        'Authorization: Token super_secret_999 | Authorization: ApiKey my_key_888 | Authorization: AWS4-HMAC-SHA256 Credential=AKIA123/sig',
    );
    expect($authMsg)
        ->toContain('[redacted]')
        ->not->toContain('super_secret_999')
        ->not->toContain('my_key_888')
        ->not->toContain('AKIA123')
        ->and($service->sanitizeErrorMessage($authMsg))->toBe($authMsg);

    $cookieMsg = $service->sanitizeErrorMessage('Cookie: theme=dark; laravel_session=sess_secret_777');
    expect($cookieMsg)
        ->toContain('Cookie: [redacted]')
        ->not->toContain('sess_secret_777')
        ->and($service->sanitizeErrorMessage($cookieMsg))->toBe($cookieMsg);

    $jwtMsg = $service->sanitizeErrorMessage(
        'JWE eyJhbGciOiJkaXIifQ.eyJlbmMiOiJBMjU2In0.iv12345678.cipher123456.tag123456 unsigned eyJhbGciOiJub25lIn0.eyJzdWIiOiIxMjM0NSJ9. end',
    );
    expect($jwtMsg)
        ->toBe('JWE [jwt] unsigned [jwt] end')
        ->and($service->sanitizeErrorMessage($jwtMsg))->toBe($jwtMsg);

    expect($service->reportError('CRITICAL', 'Disk full'))->toBeTrue();

    Http::assertSent(fn (Request $request): bool => ($request['error_type'] ?? null) === 'critical');
});

it('redacts PHP array => secrets, RFC 6265 quoted cookies, and Digest auth without mangling normal English phrases', function (): void {
    $service = app(TelemetryService::class);

    $phpArray = $service->sanitizeErrorMessage(
        "Validation failed: 'password' => 'my_real_secret_123', [\"api_key\" => \"super_secret_key_999\"]",
    );
    expect($phpArray)
        ->toContain('password => [redacted]', 'api_key => [redacted]')
        ->not->toContain('my_real_secret_123')
        ->not->toContain('super_secret_key_999');

    $quotedCookie = $service->sanitizeErrorMessage('Set-Cookie: session="my_secret_cookie_val"; Path=/; HttpOnly');
    expect($quotedCookie)
        ->toBe('Set-Cookie: [redacted]')
        ->and($service->sanitizeErrorMessage($quotedCookie))->toBe($quotedCookie);

    $multiQuotedCookie = $service->sanitizeErrorMessage('Cookie: theme="dark"; custom_auth=leakme456');
    expect($multiQuotedCookie)
        ->toBe('Cookie: [redacted]')
        ->not->toContain('leakme456');

    $digest = $service->sanitizeErrorMessage(
        'Authorization: Digest username="Mufasa", nonce="dcd98b7102dd2f", cnonce="0a4f113b"',
    );
    expect($digest)
        ->not->toContain('Mufasa')
        ->not->toContain('dcd98b7102dd2f')
        ->not->toContain('0a4f113b');

    expect($service->sanitizeErrorMessage('Token mismatch exception during Basic validation failed'))
        ->toBe('Token mismatch exception during Basic validation failed');
});

it('sanitizes raw laravel.log entries in telemetry:report command before sending heartbeat', function (): void {
    Http::fake([
        'https://telemetry.skyport.dev/v1/report' => Http::response(['ok' => true], 201),
    ]);

    $logPath = storage_path('logs/laravel.log');
    $backup = File::exists($logPath) ? File::get($logPath) : null;

    File::ensureDirectoryExists(dirname($logPath));
    File::put($logPath, implode("\n", [
        '[2026-11-27 12:00:00] skyport-panel.ERROR: Failed connecting to https://root:supersecret@10.20.30.40/api?token=leaked123 for admin@skyport.sh in /var/www/skyport/app/Jobs/SyncJob.php {"userId":7,"token":"raw-secret"}',
        '[2026-11-27 12:05:00] skyport-panel.ERROR: Failed connecting to https://root:anotherpass@10.20.30.41/api?token=leaked456 for ops@skyport.sh in /var/www/skyport/app/Jobs/OtherJob.php {"userId":8,"token":"raw-secret-2"}',
    ])."\n");

    try {
        $this->artisan('telemetry:report', ['--event' => 'heartbeat'])
            ->assertSuccessful();
    } finally {
        if ($backup !== null) {
            File::put($logPath, $backup);
        } else {
            File::delete($logPath);
        }
    }

    Http::assertSent(function (Request $request): bool {
        $errors = $request['errors'] ?? [];
        $serialized = json_encode($errors, JSON_THROW_ON_ERROR);

        return count($errors) === 1
            && $errors[0]['count'] === 2
            && ! str_contains($serialized, 'supersecret')
            && ! str_contains($serialized, 'anotherpass')
            && ! str_contains($serialized, '10.20.30.40')
            && ! str_contains($serialized, 'leaked123')
            && ! str_contains($serialized, 'admin@skyport.sh')
            && ! str_contains($serialized, '/var/www/skyport')
            && ! str_contains($serialized, 'raw-secret');
    });
});

it('skips telemetry:report cleanly without sending when endpoint is unconfigured', function (): void {
    Http::fake();
    config()->set('telemetry.endpoint', '');

    $this->artisan('telemetry:report', ['--event' => 'heartbeat'])
        ->expectsOutputToContain('not configured')
        ->assertSuccessful();

    Http::assertNothingSent();
});

it('reads telemetry enabled state from config with database fallback', function (): void {
    $service = app(AppSettingsService::class);

    config()->set('telemetry.enabled', false);
    expect($service->telemetryEnabled())->toBeFalse();

    config()->set('telemetry.enabled', true);
    expect($service->telemetryEnabled())->toBeTrue();

    config()->set('telemetry.enabled', null);
    $service->setTelemetryEnabled(false);
    expect($service->telemetryEnabled())->toBeFalse();

    $service->setTelemetryEnabled(true);
    expect($service->telemetryEnabled())->toBeTrue();
});

it('includes instance_id, panel metadata, totals, and anonymized nodes without PII in heartbeat payloads', function (): void {
    Http::fake([
        'https://telemetry.skyport.dev/v1/report' => Http::response(['ok' => true], 201),
    ]);

    config()->set('app.key', 'base64:dGVzdC1hcHAta2V5LXNlY3JldC0xMjM0NTY3ODkwMTI=');

    $admin = User::factory()->create([
        'email' => 'secret-admin@example.com',
        'is_admin' => true,
    ]);
    $user = User::factory()->create([
        'email' => 'secret-user@example.com',
        'is_admin' => false,
    ]);
    $node = Node::factory()->create([
        'name' => 'Secret-Node-EU-01',
        'fqdn' => 'secret-node.internal.example.net',
        'status' => 'online',
        'last_seen_at' => now(),
        'daemon_uuid' => '550e8400-e29b-41d4-a716-446655440000',
        'daemon_version' => '1.0.0-alpha8',
        'system_info' => [
            'os' => 'Ubuntu 24.04 LTS',
            'kernel_version' => '6.8.0-31-generic',
            'arch' => 'x86_64',
            'cpu_threads' => 16,
            'memory_mb' => 65536,
            'docker_version' => '27.1.1',
            'cgroup_driver' => 'systemd',
            'cgroup_version' => '2',
            'storage_driver' => 'overlay2',
            'containers_running' => 4,
            'containers_stopped' => 1,
            'containers_total' => 5,
        ],
    ]);

    $service = app(TelemetryService::class);
    expect($service->reportHeartbeat())->toBeTrue();

    Http::assertSent(function (Request $request) use ($node): bool {
        $data = $request->data();
        $serialized = json_encode($data, JSON_THROW_ON_ERROR);
        $expectedInstanceId = hash('sha256', (string) config('app.key'));
        $expectedNodeId = hash('sha256', config('app.key').':node:'.$node->id);

        return $data['event'] === 'heartbeat'
            && $data['instance_id'] === $expectedInstanceId
            && is_array($data['panel'] ?? null)
            && ($data['panel']['database_driver'] ?? null) === 'sqlite'
            && ($data['totals']['users'] ?? null) === 2
            && ($data['totals']['admins'] ?? null) === 1
            && ($data['totals']['nodes'] ?? null) === 1
            && ($data['totals']['online_nodes'] ?? null) === 1
            && count($data['nodes'] ?? []) === 1
            && $data['nodes'][0]['node_id'] === $expectedNodeId
            && $data['nodes'][0]['daemon_version'] === '1.0.0-alpha8'
            && $data['nodes'][0]['os'] === 'Ubuntu 24.04 LTS'
            && $data['nodes'][0]['cpu_threads'] === 16
            && $data['nodes'][0]['memory_mb'] === 65536
            && ! str_contains($serialized, 'Secret-Node-EU-01')
            && ! str_contains($serialized, 'secret-node.internal.example.net')
            && ! str_contains($serialized, '550e8400-e29b-41d4-a716-446655440000')
            && ! str_contains($serialized, 'secret-admin@example.com')
            && ! str_contains($serialized, 'secret-user@example.com')
            && ! str_contains($serialized, 'dGVzdC1hcHAta2V5');
    });
});

it('prints telemetry JSON without sending when --dry-run is passed', function (): void {
    Http::fake();
    config()->set('telemetry.enabled', false);
    config()->set('telemetry.endpoint', '');
    config()->set('app.key', 'base64:ZHJ5LXJ1bi10ZXN0LWtleS0xMjM0NTY3ODkwMTIzNDU=');

    expect(Artisan::call('telemetry:report', [
        '--event' => 'heartbeat',
        '--dry-run' => true,
    ]))->toBe(0);

    $heartbeatJson = json_decode(Artisan::output(), true, 512, JSON_THROW_ON_ERROR);
    expect($heartbeatJson['event'] ?? null)->toBe('heartbeat')
        ->and($heartbeatJson)->toHaveKeys(['panel', 'totals', 'nodes', 'instance_id', 'timestamp']);

    expect(Artisan::call('telemetry:report', [
        '--event' => 'install',
        '--dry-run' => true,
    ]))->toBe(0);

    $installJson = json_decode(Artisan::output(), true, 512, JSON_THROW_ON_ERROR);
    expect($installJson['event'] ?? null)->toBe('install')
        ->and($installJson['instance_id'] ?? null)->toBe(hash('sha256', (string) config('app.key')));

    Http::assertNothingSent();
});

it('omits nodes on heartbeat payloads when APP_KEY is empty', function (): void {
    config()->set('app.key', '');
    Node::factory()->create(['status' => 'online', 'last_seen_at' => now()]);

    $payload = app(TelemetryService::class)->buildHeartbeatPayload();

    expect($payload)->not->toHaveKey('instance_id')
        ->and($payload['nodes'])->toBe([]);
});
