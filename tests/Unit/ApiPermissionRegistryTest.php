<?php

use App\Models\ApiKey;
use App\Services\Api\ApiPermissionRegistry;

test('api permission registry resolves distinct client and application catalogs', function () {
    $registry = new ApiPermissionRegistry;

    $clientPermissions = $registry->availablePermissionsForType(ApiKey::TYPE_CLIENT);
    $appPermissions = $registry->availablePermissionsForType(ApiKey::TYPE_APPLICATION);

    expect($clientPermissions)->toContain('account.read', 'server.read', 'control.reinstall', 'file.read', 'workflow.create', 'interconnect.create')
        ->and($clientPermissions)->not->toContain('admin.servers.create')
        ->and($appPermissions)->toContain('admin.overview.read', 'admin.users.create', 'admin.nodes.configure', 'admin.servers.transfer', 'admin.api_keys.create')
        ->and($appPermissions)->not->toContain('file.read');
});

test('api key permission matching supports exact permissions, domain wildcards, and full wildcard', function () {
    expect(ApiKey::permissionsSatisfy(['*'], 'backup.create'))->toBeTrue()
        ->and(ApiKey::permissionsSatisfy(['file.*'], 'file.read'))->toBeTrue()
        ->and(ApiKey::permissionsSatisfy(['file.*'], 'file.delete'))->toBeTrue()
        ->and(ApiKey::permissionsSatisfy(['file.*'], 'backup.read'))->toBeFalse()
        ->and(ApiKey::permissionsSatisfy(['admin.servers.*'], 'admin.servers.transfer'))->toBeTrue()
        ->and(ApiKey::permissionsSatisfy(['admin.*'], 'admin.nodes.read'))->toBeTrue()
        ->and(ApiKey::permissionsSatisfy(['server.read'], 'server.read'))->toBeTrue()
        ->and(ApiKey::permissionsSatisfy([], 'server.read'))->toBeFalse();
});

test('api permission subset guard blocks privilege escalation and empty expansions', function () {
    $registry = new ApiPermissionRegistry;

    expect($registry->isSubsetOf(ApiKey::TYPE_CLIENT, ['server.read', 'backup.read'], ['server.read', 'backup.*']))->toBeTrue()
        ->and($registry->isSubsetOf(ApiKey::TYPE_CLIENT, ['backup.*'], ['backup.read', 'backup.create']))->toBeFalse()
        ->and($registry->isSubsetOf(ApiKey::TYPE_CLIENT, ['backup.delete'], ['backup.read']))->toBeFalse()
        ->and($registry->isSubsetOf(ApiKey::TYPE_CLIENT, ['*'], ['backup.*']))->toBeFalse()
        ->and($registry->isSubsetOf(ApiKey::TYPE_CLIENT, ['nonexistent.perm'], ['*']))->toBeTrue()
        ->and($registry->isSubsetOf(ApiKey::TYPE_CLIENT, ['nonexistent.perm'], ['server.read']))->toBeFalse()
        ->and($registry->isSubsetOf(ApiKey::TYPE_APPLICATION, ['admin.nodes.read'], ['admin.*']))->toBeTrue()
        ->and($registry->isSubsetOf(ApiKey::TYPE_APPLICATION, ['admin.nodes.delete'], ['admin.nodes.read']))->toBeFalse();
});

test('api key server scope fails closed on empty allowlist and opens on null', function () {
    $unrestricted = new ApiKey(['allowed_servers' => null]);
    $noneAllowed = new ApiKey(['allowed_servers' => []]);
    $scoped = new ApiKey(['allowed_servers' => [10, 20]]);

    expect($unrestricted->allowsServer(10))->toBeTrue()
        ->and($noneAllowed->allowsServer(10))->toBeFalse()
        ->and($scoped->allowsServer(10))->toBeTrue()
        ->and($scoped->allowsServer(99))->toBeFalse();
});

test('api key ip allowlist validates ipv4, ipv6, and cidr blocks cleanly', function () {
    $unrestricted = new ApiKey(['allowed_ips' => null]);
    $scoped = new ApiKey(['allowed_ips' => ['203.0.113.0/24', '2001:db8::/32']]);

    expect($unrestricted->allowsIp('127.0.0.1'))->toBeTrue()
        ->and($scoped->allowsIp('203.0.113.42'))->toBeTrue()
        ->and($scoped->allowsIp('203.0.114.42'))->toBeFalse()
        ->and($scoped->allowsIp('2001:db8:abcd::1'))->toBeTrue()
        ->and($scoped->allowsIp('2001:db9::1'))->toBeFalse()
        ->and($scoped->allowsIp(null))->toBeFalse()
        ->and((new ApiKey(['allowed_ips' => []]))->allowsIp('127.0.0.1'))->toBeFalse();
});

test('root permissions are excluded from admin wildcards', function () {
    $registry = new ApiPermissionRegistry;

    expect($registry->availablePermissionsForType(ApiKey::TYPE_APPLICATION))
        ->toContain('root.manage_admins', 'root.manage_passwords')
        ->and(ApiKey::permissionsSatisfy(['admin.users.*'], 'root.manage_admins'))->toBeFalse()
        ->and(ApiKey::permissionsSatisfy(['admin.*'], 'root.manage_admins'))->toBeFalse()
        ->and(ApiKey::permissionsSatisfy(['admin.users.*', 'admin.*'], 'root.manage_passwords'))->toBeFalse()
        ->and(ApiKey::permissionsSatisfy(['root.manage_admins'], 'root.manage_admins'))->toBeTrue()
        ->and(ApiKey::permissionsSatisfy(['root.*'], 'root.manage_passwords'))->toBeTrue()
        ->and(ApiKey::permissionsSatisfy(['*'], 'root.manage_admins'))->toBeTrue();
});
