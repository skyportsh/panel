<?php

namespace App\Console\Commands;

use Illuminate\Console\Command;
use InvalidArgumentException;

class EnvironmentSetup extends Command
{
    protected $signature = 'environment:setup
                            {--url= : The application URL}
                            {--db-connection=sqlite : The database driver (sqlite or mysql)}
                            {--db-host=127.0.0.1 : The database host}
                            {--db-port=3306 : The database port}
                            {--db-database= : The database name}
                            {--db-username= : The database username}
                            {--db-password= : The database password}
                            {--cache=database : The cache driver}
                            {--queue=database : The queue driver}
                            {--session=database : The session driver}';

    protected $description = 'Configure the environment file for production';

    public function handle(): int
    {
        $replacements = [
            'APP_ENV' => 'production',
            'APP_DEBUG' => 'false',
            'APP_URL' => (string) ($this->option('url') ?? 'http://localhost'),
            'DB_CONNECTION' => (string) $this->option('db-connection'),
            'CACHE_STORE' => (string) $this->option('cache'),
            'QUEUE_CONNECTION' => (string) $this->option('queue'),
            'SESSION_DRIVER' => (string) $this->option('session'),
        ];

        if ($this->option('db-connection') === 'mysql') {
            $replacements['DB_HOST'] = (string) $this->option('db-host');
            $replacements['DB_PORT'] = (string) $this->option('db-port');
            $replacements['DB_DATABASE'] = (string) ($this->option('db-database') ?? 'skyport');
            $replacements['DB_USERNAME'] = (string) ($this->option('db-username') ?? 'skyport');
            $replacements['DB_PASSWORD'] = (string) ($this->option('db-password') ?? '');
        }

        try {
            foreach (['url', 'db-connection', 'db-host', 'db-port', 'db-database', 'db-username', 'db-password', 'cache', 'queue', 'session'] as $option) {
                $optionValue = $this->option($option);
                if (is_string($optionValue)) {
                    $this->assertSafeEnvValue("--{$option}", $optionValue);
                }
            }

            $formatted = [];
            foreach ($replacements as $key => $value) {
                $formatted[$key] = $this->formatEnvValue($key, $value);
            }
        } catch (InvalidArgumentException $e) {
            $this->error($e->getMessage());

            return self::FAILURE;
        }

        $envPath = base_path('.env');

        if (! file_exists($envPath)) {
            if (! copy(base_path('.env.example'), $envPath)) {
                $this->error("Unable to create environment file at {$envPath}.");

                return self::FAILURE;
            }
            $this->info('Created .env from .env.example.');
        }

        $contents = file_get_contents($envPath);

        if ($contents === false) {
            $this->error("Unable to read environment file at {$envPath}.");

            return self::FAILURE;
        }

        foreach ($formatted as $key => $value) {
            // Match both commented and uncommented lines without crossing line boundaries.
            $pattern = '/^#?[ \t]*'.preg_quote($key, '/').'=[^\r\n]*/m';
            $line = "{$key}={$value}";
            $replaced = 0;

            $updated = preg_replace_callback(
                $pattern,
                static fn (): string => $line,
                $contents,
                1,
                $replaced,
            );

            if ($updated === null) {
                $this->error("Failed to update environment key {$key}.");

                return self::FAILURE;
            }

            if ($replaced > 0) {
                $contents = $updated;
            } else {
                $contents = rtrim($contents)."\n{$line}\n";
            }
        }

        if (file_put_contents($envPath, $contents) === false) {
            $this->error("Unable to write environment file at {$envPath}.");

            return self::FAILURE;
        }

        @chmod($envPath, 0600);

        $this->info('Environment configured for production.');

        return self::SUCCESS;
    }

    private function assertSafeEnvValue(string $label, string $value): void
    {
        if (str_contains($value, "\r") || str_contains($value, "\n") || str_contains($value, "\0")) {
            throw new InvalidArgumentException("Invalid control character in environment value for {$label}.");
        }
    }

    private function formatEnvValue(string $key, string $value): string
    {
        $this->assertSafeEnvValue($key, $value);

        if ($value === '') {
            return '';
        }

        if (preg_match('/^[A-Za-z0-9_.:\/@-]+$/', $value) === 1) {
            return $value;
        }

        $escaped = str_replace(['\\', '"', '$'], ['\\\\', '\\"', '\\$'], $value);

        return "\"{$escaped}\"";
    }
}
