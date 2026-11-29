<?php

use App\Rules\ValidIpOrCidr;

function validateIpOrCidr(mixed $value): bool
{
    $failed = false;

    (new ValidIpOrCidr)->validate('ip', $value, function () use (&$failed): void {
        $failed = true;
    });

    return ! $failed;
}

it('accepts valid IPv4, IPv6, and CIDR notations', function (string $value) {
    expect(validateIpOrCidr($value))->toBeTrue();
})->with([
    'ipv4 address' => '203.0.113.10',
    'ipv4 private' => '10.0.0.1',
    'ipv4 cidr 32' => '203.0.113.10/32',
    'ipv4 cidr 24' => '198.51.100.0/24',
    'ipv4 cidr 0' => '0.0.0.0/0',
    'ipv6 loopback' => '::1',
    'ipv6 address' => '2001:db8::1',
    'ipv6 cidr 64' => '2001:db8::/64',
    'ipv6 cidr 128' => '2001:db8::1/128',
    'ipv6 cidr 0' => '::/0',
]);

it('rejects malformed IPs and out-of-range CIDR prefixes', function (mixed $value) {
    expect(validateIpOrCidr($value))->toBeFalse();
})->with([
    'hostname' => 'panel.example.com',
    'ipv4 prefix too large' => '203.0.113.0/33',
    'ipv4 negative prefix' => '203.0.113.0/-1',
    'ipv4 empty prefix' => '203.0.113.0/',
    'ipv4 extra slash' => '203.0.113.0/24/1',
    'ipv6 prefix too large' => '2001:db8::/129',
    'non-numeric prefix' => '10.0.0.0/abc',
    'invalid ip octet' => '999.0.0.1/24',
    'wildcard pattern' => '192.168.1.*',
    'whitespace only' => '   ',
]);
