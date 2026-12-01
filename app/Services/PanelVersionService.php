<?php

namespace App\Services;

use InvalidArgumentException;

class PanelVersionService
{
    public const int PROTOCOL_VERSION = 2;

    public function current(): string
    {
        return (string) config('app.version');
    }

    public function protocol(): int
    {
        return (int) config('app.protocol_version', self::PROTOCOL_VERSION);
    }

    public function commit(): string
    {
        return rescue(function (): string {
            $commit = trim((string) shell_exec(sprintf(
                'git -C %s rev-parse --short HEAD 2>/dev/null',
                escapeshellarg(base_path()),
            )));

            return $commit !== '' ? $commit : 'unknown';
        }, 'unknown', false);
    }

    public function ensureCompatible(int $daemonProtocolVersion): void
    {
        if ($daemonProtocolVersion === $this->protocol()) {
            return;
        }

        throw new InvalidArgumentException($this->incompatibleMessage());
    }

    public function incompatibleMessage(): string
    {
        return sprintf(
            "This version of skyportd isn't compatible with Skyport panel protocol v%d.",
            $this->protocol(),
        );
    }
}
