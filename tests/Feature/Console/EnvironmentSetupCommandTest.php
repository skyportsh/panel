<?php

use Dotenv\Dotenv;

function withIsolatedEnvDir(Closure $callback): void
{
    $originalBasePath = app()->basePath();
    $tempDir = sys_get_temp_dir().DIRECTORY_SEPARATOR.'skyport-env-test-'.bin2hex(random_bytes(8));

    mkdir($tempDir, 0700, true);
    copy($originalBasePath.DIRECTORY_SEPARATOR.'.env.example', $tempDir.DIRECTORY_SEPARATOR.'.env.example');

    app()->setBasePath($tempDir);

    try {
        $callback($tempDir);
    } finally {
        app()->setBasePath($originalBasePath);

        foreach (['.env', '.env.example'] as $file) {
            $path = $tempDir.DIRECTORY_SEPARATOR.$file;
            if (file_exists($path)) {
                @chmod($path, 0600);
                @unlink($path);
            }
        }

        @rmdir($tempDir);
    }
}

test('environment:setup safely escapes PCRE backreferences and special characters and sets 0600 permissions', function () {
    withIsolatedEnvDir(function (string $tempDir): void {
        $password = 'p$0s$1\0\1# "quoted" \'single\'\\end';
        $database = 'sky port #1';

        $this->artisan('environment:setup', [
            '--url' => 'https://panel.example.com',
            '--db-connection' => 'mysql',
            '--db-host' => '10.0.0.5',
            '--db-port' => '3307',
            '--db-database' => $database,
            '--db-username' => 'sky$user',
            '--db-password' => $password,
        ])->assertSuccessful();

        $envPath = $tempDir.DIRECTORY_SEPARATOR.'.env';
        expect(file_exists($envPath))->toBeTrue();

        $contents = file_get_contents($envPath);
        expect($contents)->toBeString();

        $parsed = Dotenv::parse($contents);

        expect($parsed['APP_ENV'])->toBe('production')
            ->and($parsed['APP_DEBUG'])->toBe('false')
            ->and($parsed['APP_URL'])->toBe('https://panel.example.com')
            ->and($parsed['DB_CONNECTION'])->toBe('mysql')
            ->and($parsed['DB_HOST'])->toBe('10.0.0.5')
            ->and($parsed['DB_PORT'])->toBe('3307')
            ->and($parsed['DB_DATABASE'])->toBe($database)
            ->and($parsed['DB_USERNAME'])->toBe('sky$user')
            ->and($parsed['DB_PASSWORD'])->toBe($password);

        if (PHP_OS_FAMILY !== 'Windows') {
            clearstatcache(true, $envPath);
            expect(fileperms($envPath) & 0777)->toBe(0600);
        }
    });
});

test('environment:setup safely quotes appended keys missing from existing .env', function () {
    withIsolatedEnvDir(function (string $tempDir): void {
        $envPath = $tempDir.DIRECTORY_SEPARATOR.'.env';
        file_put_contents($envPath, "APP_ENV=local\nAPP_KEY=base64:existingkey\n");

        $password = 'append$0\1 # "val"';

        $this->artisan('environment:setup', [
            '--url' => 'https://panel.example.com',
            '--db-connection' => 'mysql',
            '--db-password' => $password,
        ])->assertSuccessful();

        $parsed = Dotenv::parse((string) file_get_contents($envPath));

        expect($parsed['APP_KEY'])->toBe('base64:existingkey')
            ->and($parsed['APP_ENV'])->toBe('production')
            ->and($parsed['DB_PASSWORD'])->toBe($password);
    });
});

test('environment:setup rejects newline, carriage return, and null byte injection', function (string $option, string $maliciousValue) {
    withIsolatedEnvDir(function (string $tempDir) use ($option, $maliciousValue): void {
        $envPath = $tempDir.DIRECTORY_SEPARATOR.'.env';
        $originalContents = "APP_ENV=local\nAPP_KEY=base64:originalkey\n";
        file_put_contents($envPath, $originalContents);

        $options = [
            '--db-connection' => 'mysql',
            $option => $maliciousValue,
        ];

        $this->artisan('environment:setup', $options)->assertFailed();

        expect(file_get_contents($envPath))->toBe($originalContents);
    });
})->with([
    'url newline' => ['--url', "https://example.com\nAPP_KEY=base64:injected"],
    'url carriage return' => ['--url', "https://example.com\rAPP_KEY=base64:injected"],
    'url null byte' => ['--url', "https://example.com\0APP_KEY=base64:injected"],
    'db-password newline' => ['--db-password', "secret\nAPP_KEY=base64:injected"],
    'db-password carriage return' => ['--db-password', "secret\rAPP_KEY=base64:injected"],
    'db-password null byte' => ['--db-password', "secret\0APP_KEY=base64:injected"],
]);

test('environment:setup fails without creating .env when an option contains control characters', function () {
    withIsolatedEnvDir(function (string $tempDir): void {
        $envPath = $tempDir.DIRECTORY_SEPARATOR.'.env';

        $this->artisan('environment:setup', [
            '--url' => "https://example.com\nAPP_KEY=base64:injected",
        ])->assertFailed();

        expect(file_exists($envPath))->toBeFalse();
    });
});
