<?php

/**
 * @return array<string, string>
 */
function envExampleValues(): array
{
    $values = [];

    foreach (file(dirname(__DIR__, 2).'/.env.example', FILE_IGNORE_NEW_LINES) as $line) {
        if (preg_match('/^([A-Z0-9_]+)=(.*)$/', trim($line), $matches) === 1) {
            $values[$matches[1]] = trim($matches[2], '"');
        }
    }

    return $values;
}

test('.env.example ships production-safe defaults', function () {
    $values = envExampleValues();

    expect($values['APP_ENV'])->toBe('production')
        ->and($values['APP_DEBUG'])->toBe('false')
        ->and($values['SESSION_SECURE_COOKIE'])->toBe('true');
});

test('.env.example documents TRUSTED_PROXIES and the proxy rate limit pitfall', function () {
    $contents = file_get_contents(dirname(__DIR__, 2).'/.env.example');

    expect($contents)->toContain('TRUSTED_PROXIES=')
        ->and($contents)->toContain('passkeys.login');
});
