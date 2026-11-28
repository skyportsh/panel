<?php

use App\Models\DatabaseHost;
use App\Services\Database\PdoDatabaseProvisioner;

test('assertValidHost rejects malicious or invalid hosts and ports', function (string $host, int $port) {
    $model = new DatabaseHost([
        'host' => $host,
        'port' => $port,
    ]);

    expect(fn () => PdoDatabaseProvisioner::assertValidHost($model))
        ->toThrow(InvalidArgumentException::class);
})->with([
    'imds ipv4' => ['169.254.169.254', 3306],
    'metadata hostname' => ['metadata.google.internal', 3306],
    'unspecified ip' => ['0.0.0.0', 3306],
    'url delimiter' => ['db.example.com:3306/mysql', 3306],
    'hex ipv4' => ['0x7f000001', 3306],
    'port zero' => ['127.0.0.1', 0],
    'port overflow' => ['127.0.0.1', 65536],
]);

test('assertValidHost accepts valid hostname and ipv4 with valid port', function () {
    $host = new DatabaseHost([
        'host' => 'db.internal.example',
        'port' => 3306,
    ]);

    PdoDatabaseProvisioner::assertValidHost($host);

    expect(true)->toBeTrue();
});

test('identifier, remote, and password validators enforce strict allowlists', function () {
    PdoDatabaseProvisioner::assertValidDatabaseName('s1_players_data');
    PdoDatabaseProvisioner::assertValidUsername('u1_abc123def4');
    PdoDatabaseProvisioner::assertValidRemote('%');
    PdoDatabaseProvisioner::assertValidRemote('172.18.0.%');
    PdoDatabaseProvisioner::assertValidRemote('localhost');
    PdoDatabaseProvisioner::assertValidPassword('Abcdef123456Ghij7890');

    expect(fn () => PdoDatabaseProvisioner::assertValidDatabaseName('bad-name'))->toThrow(InvalidArgumentException::class);
    expect(fn () => PdoDatabaseProvisioner::assertValidDatabaseName('semi;colon'))->toThrow(InvalidArgumentException::class);
    expect(fn () => PdoDatabaseProvisioner::assertValidUsername("user'injection"))->toThrow(InvalidArgumentException::class);
    expect(fn () => PdoDatabaseProvisioner::assertValidRemote("127.0.0.1' OR '1'='1"))->toThrow(InvalidArgumentException::class);
    expect(fn () => PdoDatabaseProvisioner::assertValidRemote('bad..host'))->toThrow(InvalidArgumentException::class);
    expect(fn () => PdoDatabaseProvisioner::assertValidPassword('short'))->toThrow(InvalidArgumentException::class);
    expect(fn () => PdoDatabaseProvisioner::assertValidPassword("bad'password1234"))->toThrow(InvalidArgumentException::class);
});

test('connection failure sanitizes credentials from error messages', function () {
    $provisioner = new PdoDatabaseProvisioner;
    $host = (new DatabaseHost)->setRawAttributes([
        'host' => 'metadata.google.internal',
        'port' => 3306,
        'username' => 'root',
    ]);

    expect(fn () => $provisioner->testConnection($host))
        ->toThrow(InvalidArgumentException::class);

    $method = new ReflectionMethod($provisioner, 'sanitizeMessage');
    $sanitized = $method->invoke(
        $provisioner,
        'Access denied using password SuperSecretHostPass123 and DbPass987654321',
        'SuperSecretHostPass123',
        'DbPass987654321',
    );

    expect($sanitized)
        ->not->toContain('SuperSecretHostPass123')
        ->not->toContain('DbPass987654321')
        ->toContain('[redacted]');
});
