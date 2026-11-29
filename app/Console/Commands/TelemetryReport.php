<?php

namespace App\Console\Commands;

use App\Services\TelemetryService;
use Illuminate\Console\Command;

class TelemetryReport extends Command
{
    protected $signature = 'telemetry:report
                            {--event=heartbeat : The event type to report (install, heartbeat)}
                            {--dry-run : Print the telemetry payload as JSON without sending it}';

    protected $description = 'Send anonymous telemetry report to help improve Skyport';

    public function handle(TelemetryService $telemetry): int
    {
        $event = (string) $this->option('event');

        if ($this->option('dry-run')) {
            return match ($event) {
                'install' => $this->dryRunInstall($telemetry),
                'heartbeat' => $this->dryRunHeartbeat($telemetry),
                default => $this->invalidEvent($event),
            };
        }

        if (! $telemetry->isEnabled()) {
            $this->components->info('Telemetry is disabled — skipping.');

            return self::SUCCESS;
        }

        if (! $telemetry->isConfigured()) {
            $this->components->info('Telemetry endpoint is not configured — skipping.');

            return self::SUCCESS;
        }

        return match ($event) {
            'install' => $this->reportInstall($telemetry),
            'heartbeat' => $this->reportHeartbeat($telemetry),
            default => $this->invalidEvent($event),
        };
    }

    private function dryRunInstall(TelemetryService $telemetry): int
    {
        $payload = $telemetry->buildInstallPayload();
        if ($payload === null) {
            $this->components->warn('APP_KEY is empty — install telemetry payload cannot be generated.');

            return self::SUCCESS;
        }

        $payload['timestamp'] = now()->toIso8601String();
        $this->line((string) json_encode($payload, JSON_PRETTY_PRINT | JSON_UNESCAPED_SLASHES));

        return self::SUCCESS;
    }

    private function dryRunHeartbeat(TelemetryService $telemetry): int
    {
        $errors = $this->collectRecentErrors($telemetry);
        $payload = $telemetry->buildHeartbeatPayload($errors);
        $payload['timestamp'] = now()->toIso8601String();

        $this->line((string) json_encode($payload, JSON_PRETTY_PRINT | JSON_UNESCAPED_SLASHES));

        return self::SUCCESS;
    }

    private function reportInstall(TelemetryService $telemetry): int
    {
        $this->components->info('Sending install telemetry...');

        if ($telemetry->reportInstall()) {
            $this->components->info('Install event reported.');

            return self::SUCCESS;
        }

        $this->components->warn('Could not send install telemetry (this is non-critical).');

        return self::SUCCESS;
    }

    private function reportHeartbeat(TelemetryService $telemetry): int
    {
        $errors = $this->collectRecentErrors($telemetry);

        if ($telemetry->reportHeartbeat($errors)) {
            $this->components->info('Heartbeat reported with '.min(count($errors), TelemetryService::MAX_ERRORS_PER_REPORT).' error type(s).');

            return self::SUCCESS;
        }

        $this->components->warn('Could not send heartbeat telemetry (this is non-critical).');

        return self::SUCCESS;
    }

    /**
     * Collect, sanitize, and aggregate recent errors from the log.
     *
     * @return list<array{type: string, message: string, count: int}>
     */
    private function collectRecentErrors(TelemetryService $telemetry): array
    {
        $logPath = storage_path('logs/laravel.log');

        if (! file_exists($logPath)) {
            return [];
        }

        // Read the last 100KB of the log file
        $handle = fopen($logPath, 'r');
        if (! $handle) {
            return [];
        }

        $fileSize = filesize($logPath);
        if ($fileSize === false || $fileSize === 0) {
            fclose($handle);

            return [];
        }

        $readSize = min($fileSize, 100 * 1024);
        fseek($handle, -$readSize, SEEK_END);
        $content = fread($handle, $readSize);
        fclose($handle);

        if (! $content) {
            return [];
        }

        // Extract error-level entries
        preg_match_all(
            '/\[\d{4}-\d{2}-\d{2}[T ]\d{2}:\d{2}:\d{2}[^\]]*\]\s*[\w.-]+\.(ERROR|CRITICAL|EMERGENCY):\s*(.+?)(?=\n\[|\z)/s',
            $content,
            $matches,
            PREG_SET_ORDER,
        );

        $grouped = [];
        foreach ($matches as $match) {
            $type = strtolower($match[1]);
            // Take only the first line of the error message and sanitize before grouping
            $rawMessage = trim(explode("\n", $match[2])[0]);
            $message = $telemetry->sanitizeErrorMessage($rawMessage);

            if ($message === '') {
                continue;
            }

            $key = $type.'|'.$message;

            if (! isset($grouped[$key])) {
                $grouped[$key] = [
                    'type' => $type,
                    'message' => $message,
                    'count' => 0,
                ];
            }
            $grouped[$key]['count']++;
        }

        return array_values($grouped);
    }

    private function invalidEvent(string $event): int
    {
        $this->components->error("Unknown telemetry event: {$event}");
        $this->components->info('Supported events: install, heartbeat');

        return self::FAILURE;
    }
}
