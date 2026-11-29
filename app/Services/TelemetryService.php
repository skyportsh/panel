<?php

namespace App\Services;

use App\Models\Allocation;
use App\Models\Backup;
use App\Models\Cargo;
use App\Models\Interconnect;
use App\Models\Location;
use App\Models\Node;
use App\Models\Server;
use App\Models\User;
use App\Models\Workflow;
use Illuminate\Http\Client\ConnectionException;
use Illuminate\Http\Client\RequestException;
use Illuminate\Support\Facades\DB;
use Illuminate\Support\Facades\Http;
use Illuminate\Support\Facades\Log;
use Illuminate\Support\Facades\Schema;
use PDO;

class TelemetryService
{
    /**
     * Maximum number of error reports to include per telemetry payload.
     */
    public const MAX_ERRORS_PER_REPORT = 50;

    /**
     * Maximum number of node entries to include per telemetry payload.
     */
    public const MAX_NODES_PER_REPORT = 100;

    /**
     * Maximum allowed length for sanitized error messages.
     */
    private const MAX_ERROR_MESSAGE_LENGTH = 500;

    /**
     * Maximum allowed length for error types.
     */
    private const MAX_ERROR_TYPE_LENGTH = 100;

    /**
     * Maximum allowed count per error entry.
     */
    private const MAX_ERROR_COUNT = 100_000;

    /**
     * Localhost hostnames permitted to use plain HTTP endpoints (e.g. local dev/testing).
     *
     * @var list<string>
     */
    private const LOOPBACK_HOSTS = ['localhost', '127.0.0.1', '::1', '[::1]'];

    public function __construct(
        private AppSettingsService $settings,
    ) {}

    /**
     * Whether telemetry collection is enabled.
     */
    public function isEnabled(): bool
    {
        return $this->settings->telemetryEnabled();
    }

    /**
     * Whether telemetry has a valid endpoint configured.
     */
    public function isConfigured(): bool
    {
        return $this->endpoint() !== null;
    }

    /**
     * Report an install event (called once during installation).
     * Uses a SHA-256 hash of APP_KEY as instance ID to prevent duplicate counting.
     */
    public function reportInstall(): bool
    {
        $payload = $this->buildInstallPayload();
        if ($payload === null) {
            return false;
        }

        return $this->send($payload);
    }

    /**
     * Build the anonymous install telemetry payload, or null when APP_KEY is missing.
     *
     * @return array<string, mixed>|null
     */
    public function buildInstallPayload(): ?array
    {
        $instanceId = $this->instanceId();
        if ($instanceId === null) {
            return null;
        }

        return [
            'event' => 'install',
            'instance_id' => $instanceId,
            'panel_version' => $this->panelVersion(),
            'php_version' => PHP_MAJOR_VERSION.'.'.PHP_MINOR_VERSION,
        ];
    }

    /**
     * Report a periodic heartbeat with sanitized errors and anonymous fleet metrics.
     *
     * @param  array<int, array{type: string, message: string, count: int}>  $errors
     */
    public function reportHeartbeat(array $errors = []): bool
    {
        return $this->send($this->buildHeartbeatPayload($errors));
    }

    /**
     * Build the anonymous heartbeat telemetry payload without transmitting it.
     *
     * @param  array<int, array{type: string, message: string, count: int}>  $errors
     * @return array<string, mixed>
     */
    public function buildHeartbeatPayload(array $errors = []): array
    {
        $payload = [
            'event' => 'heartbeat',
            'panel_version' => $this->panelVersion(),
            'php_version' => PHP_MAJOR_VERSION.'.'.PHP_MINOR_VERSION,
            'panel' => $this->collectPanelMetadata(),
            'totals' => $this->collectTotals(),
            'nodes' => $this->collectNodes(),
            'errors' => $this->sanitizeErrors($errors),
        ];

        $instanceId = $this->instanceId();
        if ($instanceId !== null) {
            $payload['instance_id'] = $instanceId;
        }

        return $payload;
    }

    /**
     * Report an error/issue type for later aggregation.
     */
    public function reportError(string $type, string $message): bool
    {
        $sanitizedMessage = $this->sanitizeErrorMessage($message);
        if ($sanitizedMessage === '') {
            return false;
        }

        $payload = [
            'event' => 'error',
            'panel_version' => $this->panelVersion(),
            'error_type' => $this->sanitizeErrorType($type),
            'error_message' => $sanitizedMessage,
        ];

        $instanceId = $this->instanceId();
        if ($instanceId !== null) {
            $payload['instance_id'] = $instanceId;
        }

        return $this->send($payload);
    }

    /**
     * Strip potentially sensitive data from error messages before transmission.
     * Idempotent across repeated calls.
     */
    public function sanitizeErrorMessage(string $message): string
    {
        // Strip standalone or trailing Laravel/Monolog JSON context objects (including truncated ones)
        $message = preg_replace('/(?:^|\s+)\{"[a-zA-Z0-9_.-]+":.*$/s', '', $message) ?? $message;
        $message = preg_replace('/(?:^|\s+)(?:\[\]|\{\})\s*$/', '', $message) ?? $message;

        // Redact PEM private key blocks
        $message = preg_replace(
            '/-----BEGIN [A-Z0-9 ]*PRIVATE KEY-----[\s\S]*?(?:-----END [A-Z0-9 ]*PRIVATE KEY-----|$)/',
            '[redacted]',
            $message,
        ) ?? $message;

        // Redact embedded SQL queries from QueryException messages (including multiline)
        $message = preg_replace('/\(Connection:\s*[^,)]+,\s*SQL:\s*.*$/is', '(SQL: [redacted])', $message) ?? $message;
        $message = preg_replace('/\(SQL:\s*.*$/is', '(SQL: [redacted])', $message) ?? $message;

        // Redact raw SQL statements and database driver value leaks
        $message = preg_replace(
            '/\b(?:SELECT|INSERT\s+INTO|UPDATE|DELETE\s+FROM)\b[^;]*?(?:\bWHERE\b|\bVALUES\b|\bSET\b).*$/is',
            '[sql redacted]',
            $message,
        ) ?? $message;
        $message = preg_replace('/Duplicate entry \'[^\']*\'/i', "Duplicate entry '[redacted]'", $message) ?? $message;
        $message = preg_replace('/Key \([^)]+\)=\([^)]+\)/i', 'Key ([redacted])=([redacted])', $message) ?? $message;

        // Redact Authorization header schemes and standalone credential-like scheme tokens
        $message = preg_replace('/\b(Authorization\s*:\s*(?:Bearer|Basic|Token|ApiKey))\s+(?!\[redacted\])[A-Za-z0-9._~+\/-]+=*/i', '$1 [redacted]', $message) ?? $message;
        $message = preg_replace('/\b(Bearer)\s+(?!\[redacted\])[A-Za-z0-9._~+\/-]+=*/i', '$1 [redacted]', $message) ?? $message;
        $message = preg_replace('/\b(Basic|Token|ApiKey)\s+(?!\[redacted\])(?:(?=[A-Za-z0-9._~+\/-]*[\d._~+\/-])[A-Za-z0-9._~+\/-]{4,}=*|[A-Za-z0-9._~+\/-]{16,}=*)/i', '$1 [redacted]', $message) ?? $message;
        $message = preg_replace('/\b(AWS4-HMAC-SHA256|Digest)\s+(?!\[redacted\])(?:[^\r\n"\'}\]]+|"(?:\\\\.|[^"\\\\])*(?:"|$))+/i', '$1 [redacted]', $message) ?? $message;

        // Redact entire Cookie / Set-Cookie header value lists (including RFC 6265 quoted cookie values)
        $message = preg_replace(
            '/\b((?:Set-)?Cookie\s*[:=])(?!\s*\[redacted\])\s*(?:"(?:\\\\.|[^"\\\\])*(?:"|$)|[^\r\n"\'}\]]+(?:"(?:\\\\.|[^"\\\\])*(?:"|$)[^\r\n"\'}\]]*)*)/i',
            '$1 [redacted]',
            $message,
        ) ?? $message;

        // Redact JWTs / unsigned JWTs / 5-part JWE tokens
        $message = preg_replace('/\bey[A-Za-z0-9_-]{6,}(?:\.[A-Za-z0-9_-]{6,}){1,3}\.[A-Za-z0-9_-]*(?![A-Za-z0-9_.-])/', '[jwt]', $message) ?? $message;

        // Redact Laravel base64-encoded keys (e.g. APP_KEY)
        $message = preg_replace('/\bbase64:[A-Za-z0-9+\/=]{16,}/i', '[redacted]', $message) ?? $message;

        // Redact known provider/API secret token prefixes
        $message = preg_replace(
            '/\b(?:sk_(?:live|test)_[A-Za-z0-9]+|rk_(?:live|test)_[A-Za-z0-9]+|whsec_[A-Za-z0-9]+|gh[pousr]_[A-Za-z0-9_]{20,}|github_pat_[A-Za-z0-9_]{20,}|xox[baprs]-[A-Za-z0-9-]{10,}|(?:AKIA|ASIA)[0-9A-Z]{16}|sk-(?:proj|ant)-[A-Za-z0-9_-]{20,}|SG\.[A-Za-z0-9_-]{16,}\.[A-Za-z0-9_-]{16,}|ptl[ac]_[A-Za-z0-9]{20,})\b/',
            '[redacted]',
            $message,
        ) ?? $message;

        // Redact sensitive key=value / key: value / PHP array => pairs (including prefixed/suffixed, JSON-quoted, escaped quotes, and truncated quotes)
        $message = preg_replace(
            '/(?:"|\')?\b([a-z0-9_.-]*(?:password|passwd|pwd|secret|token|api[_-]?key|apikey|access[_-]?key|private[_-]?key|client[_-]?secret|cookie|set-cookie|session|authorization|app_key|telemetry_key|dsn)[a-z0-9_.-]*)\b(?:"|\')?(\s*(?:=>|[:=]))(?!\s*\[redacted\])(\s*)(?:"(?:\\\\.|[^"\\\\])*(?:"|$)|\'(?:\\\\.|[^\'\\\\])*(?:\'|$)|[^\s,;&\'"}\]]+)/i',
            '$1$2$3[redacted]',
            $message,
        ) ?? $message;

        // Redact URL userinfo (greedy to last @ in authority so passwords containing @ don't leak)
        $message = preg_replace('~\b([a-z][a-z0-9+.-]*://)(?!\[credentials\]@)[^\s/?#]+@~i', '$1[credentials]@', $message) ?? $message;

        // Strip URL query strings and fragments (any scheme, including #fragment without ?)
        $message = preg_replace(
            '~\b([a-z][a-z0-9+.-]*://[^\s?#"\']+)(?:\?(?!\[redacted\])[^\s#"\']*(?:#[^\s"\']*)?|#[^\s"\']+)~i',
            '$1?[redacted]',
            $message,
        ) ?? $message;

        // Remove emails
        $message = preg_replace('/[a-zA-Z0-9._%+-]+@[a-zA-Z0-9.-]+\.[a-zA-Z]{2,}/', '[email]', $message) ?? $message;

        // Remove IPv4 (with optional port) and IPv6 addresses (avoiding HH:MM:SS timestamps)
        $message = preg_replace('/\b(?:\d{1,3}\.){3}\d{1,3}(?::\d{1,5})?\b/', '[ip]', $message) ?? $message;
        $message = preg_replace(
            '/(?<![A-Za-z0-9:])(?:(?:[0-9a-fA-F]{1,4}:){3,7}[0-9a-fA-F]{1,4}|(?:[0-9a-fA-F]{1,4}:){1,7}:|:(?::[0-9a-fA-F]{1,4}){1,7}|(?:[0-9a-fA-F]{1,4}:){1,6}(?::[0-9a-fA-F]{1,4}){1,6}|::ffff:\[ip\]|::1)(?![A-Za-z0-9:])/i',
            '[ip]',
            $message,
        ) ?? $message;

        // Remove Windows and Unix file paths
        $message = preg_replace('/\b[A-Za-z]:(?:\\\\\\\\|\\\\|\/)[^\s\'"(),;]+/', '[path]', $message) ?? $message;
        $message = preg_replace(
            '#(?<![a-zA-Z0-9:])/(?:[a-zA-Z0-9_.@-]+/)*[a-zA-Z0-9_.@-]+\.(?:php|js|ts|tsx|jsx|env|log|sqlite3?|db|key|pem|crt|p12|pfx|jks|pub|json|ya?ml|conf|ini|sh|sql|txt|bak)\b#i',
            '[path]',
            $message,
        ) ?? $message;
        $message = preg_replace(
            '#(?<![a-zA-Z0-9:])/(?:var|home|etc|opt|srv|root|tmp|usr|private|Users|app|data|mnt|run|proc|www|code|Library)/[^\s\'"(),;]+#',
            '[path]',
            $message,
        ) ?? $message;

        // Redact long opaque hex tokens (32+ hex characters)
        $message = preg_replace('/\b[a-fA-F0-9]{32,}\b/', '[redacted]', $message) ?? $message;

        // Normalize whitespace/control characters and truncate
        $message = preg_replace('/[\x00-\x1F\x7F]+/', ' ', $message) ?? $message;
        $message = trim(preg_replace('/\s{2,}/', ' ', $message) ?? $message);

        return mb_substr($message, 0, self::MAX_ERROR_MESSAGE_LENGTH);
    }

    /**
     * Sanitize and re-aggregate heartbeat error entries before transmission.
     *
     * @param  array<int, array{type: string, message: string, count: int}>  $errors
     * @return list<array{type: string, message: string, count: int}>
     */
    private function sanitizeErrors(array $errors): array
    {
        $grouped = [];

        foreach ($errors as $error) {
            if (! is_array($error)) {
                continue;
            }

            $type = $this->sanitizeErrorType((string) ($error['type'] ?? 'error'));
            $message = $this->sanitizeErrorMessage((string) ($error['message'] ?? ''));

            if ($message === '') {
                continue;
            }

            $count = max(1, min(self::MAX_ERROR_COUNT, (int) ($error['count'] ?? 1)));
            $key = $type.'|'.$message;

            if (! isset($grouped[$key])) {
                $grouped[$key] = [
                    'type' => $type,
                    'message' => $message,
                    'count' => 0,
                ];
            }

            $grouped[$key]['count'] = min(self::MAX_ERROR_COUNT, $grouped[$key]['count'] + $count);
        }

        return array_slice(array_values($grouped), 0, self::MAX_ERRORS_PER_REPORT);
    }

    private function sanitizeErrorType(string $type): string
    {
        $type = preg_replace('/[\x00-\x1F\x7F]+/', ' ', $type) ?? $type;
        $type = strtolower(trim($type));

        if ($type === '') {
            return 'error';
        }

        return mb_substr($type, 0, self::MAX_ERROR_TYPE_LENGTH);
    }

    /**
     * Send a telemetry payload if telemetry is enabled and properly configured.
     *
     * @param  array<string, mixed>  $payload
     */
    private function send(array $payload): bool
    {
        if (! $this->isEnabled()) {
            return false;
        }

        $endpoint = $this->endpoint();
        if ($endpoint === null) {
            Log::debug('Telemetry skipped: endpoint is not configured or invalid.');

            return false;
        }

        $payload['timestamp'] = now()->toIso8601String();

        try {
            $response = Http::timeout(5)
                ->retry(
                    2,
                    100,
                    fn (\Throwable $exception): bool => $exception instanceof ConnectionException
                        || ($exception instanceof RequestException && $exception->response->serverError()),
                    throw: false,
                )
                ->withoutRedirecting()
                ->post($endpoint, $payload);

            return $response->successful();
        } catch (\Throwable $e) {
            // Telemetry must never interrupt normal operation.
            Log::debug('Telemetry send failed: '.$this->sanitizeErrorMessage($e->getMessage()));

            return false;
        }
    }

    /**
     * Resolve and validate the configured telemetry endpoint URL.
     */
    private function endpoint(): ?string
    {
        $endpoint = trim((string) config('telemetry.endpoint', ''));

        if ($endpoint === '' || filter_var($endpoint, FILTER_VALIDATE_URL) === false) {
            return null;
        }

        $parts = parse_url($endpoint);
        if (! is_array($parts)) {
            return null;
        }

        // Reject embedded credentials, query strings, or fragments in the endpoint URL
        if (isset($parts['user']) || isset($parts['pass']) || isset($parts['query']) || isset($parts['fragment'])) {
            return null;
        }

        $scheme = strtolower((string) ($parts['scheme'] ?? ''));
        $host = strtolower((string) ($parts['host'] ?? ''));

        if ($host === '') {
            return null;
        }

        if ($scheme === 'https') {
            return $endpoint;
        }

        if ($scheme === 'http' && in_array($host, self::LOOPBACK_HOSTS, true)) {
            return $endpoint;
        }

        return null;
    }

    private function panelVersion(): string
    {
        return (string) config('app.version', 'unknown');
    }

    /**
     * Anonymous, unique identifier for this panel instance.
     * Derived from APP_KEY so it's stable across restarts/upgrades and cannot be reversed.
     */
    private function instanceId(): ?string
    {
        $appKey = trim((string) config('app.key', ''));
        if ($appKey === '') {
            return null;
        }

        return hash('sha256', $appKey);
    }

    /**
     * Collect non-sensitive runtime driver and version metadata for this panel.
     *
     * @return array<string, string|null>
     */
    private function collectPanelMetadata(): array
    {
        $connection = (string) config('database.default', 'unknown');
        $databaseDriver = (string) config("database.connections.{$connection}.driver", $connection);

        return [
            'database_driver' => mb_substr($databaseDriver, 0, 50),
            'database_version' => $this->databaseVersion(),
            'cache_driver' => mb_substr((string) config('cache.default', 'unknown'), 0, 50),
            'queue_driver' => mb_substr((string) config('queue.default', 'unknown'), 0, 50),
            'session_driver' => mb_substr((string) config('session.driver', 'unknown'), 0, 50),
            'filesystem_driver' => mb_substr((string) config('filesystems.default', 'unknown'), 0, 50),
        ];
    }

    private function databaseVersion(): ?string
    {
        try {
            $version = DB::connection()->getPdo()->getAttribute(PDO::ATTR_SERVER_VERSION);
            if (! is_string($version) || trim($version) === '') {
                return null;
            }

            return mb_substr(trim($version), 0, 64);
        } catch (\Throwable) {
            return null;
        }
    }

    /**
     * Collect aggregate resource counts across the panel database.
     *
     * @return array<string, int>
     */
    private function collectTotals(): array
    {
        return [
            'users' => $this->safeCount('users', static fn (): int => User::query()->count()),
            'admins' => $this->safeCount('users', static fn (): int => User::query()->where('is_admin', true)->count()),
            'locations' => $this->safeCount('locations', static fn (): int => Location::query()->count()),
            'nodes' => $this->safeCount('nodes', static fn (): int => Node::query()->count()),
            'online_nodes' => $this->safeCount('nodes', static fn (): int => Node::query()
                ->where('status', 'online')
                ->where('last_seen_at', '>=', now()->subMinutes(2))
                ->count()),
            'servers' => $this->safeCount('servers', static fn (): int => Server::query()->count()),
            'allocations' => $this->safeCount('allocations', static fn (): int => Allocation::query()->count()),
            'allocated_allocations' => $this->safeCount('allocations', static fn (): int => Allocation::query()->whereNotNull('server_id')->count()),
            'cargos' => $this->safeCount('cargos', static fn (): int => Cargo::query()->count()),
            'backups' => $this->safeCount('backups', static fn (): int => Backup::query()->count()),
            'backup_size_bytes' => $this->safeCount('backups', static fn (): int => (int) Backup::query()->sum('size_bytes')),
            'workflows' => $this->safeCount('workflows', static fn (): int => Workflow::query()->count()),
            'interconnects' => $this->safeCount('interconnects', static fn (): int => Interconnect::query()->count()),
        ];
    }

    /**
     * @param  callable(): int  $callback
     */
    private function safeCount(string $table, callable $callback): int
    {
        try {
            if (! Schema::hasTable($table)) {
                return 0;
            }

            return max(0, $callback());
        } catch (\Throwable) {
            return 0;
        }
    }

    /**
     * Collect anonymized node summaries without hostnames, IPs, names, or raw daemon UUIDs.
     *
     * @return list<array<string, int|string|null>>
     */
    private function collectNodes(): array
    {
        $appKey = trim((string) config('app.key', ''));
        if ($appKey === '') {
            return [];
        }

        try {
            if (! Schema::hasTable('nodes')) {
                return [];
            }

            $nodes = Node::query()
                ->orderByDesc('last_seen_at')
                ->orderBy('id')
                ->limit(self::MAX_NODES_PER_REPORT)
                ->get(['id', 'status', 'last_seen_at', 'daemon_version', 'system_info']);
        } catch (\Throwable) {
            return [];
        }

        $result = [];
        $stringFields = [
            'os' => 128,
            'kernel_version' => 128,
            'arch' => 64,
            'docker_version' => 128,
            'cgroup_driver' => 64,
            'cgroup_version' => 32,
            'storage_driver' => 64,
        ];
        $integerFields = [
            'cpu_threads',
            'memory_mb',
            'containers_running',
            'containers_stopped',
            'containers_total',
        ];

        foreach ($nodes as $node) {
            $entry = [
                'node_id' => $this->anonymizedNodeId($appKey, (int) $node->id),
                'status' => $node->connectionStatus(),
                'daemon_version' => is_string($node->daemon_version) && trim($node->daemon_version) !== ''
                    ? mb_substr(trim($node->daemon_version), 0, 50)
                    : null,
            ];

            $systemInfo = is_array($node->system_info) ? $node->system_info : [];

            foreach ($stringFields as $field => $maxLength) {
                $val = $systemInfo[$field] ?? null;
                if (is_string($val)) {
                    $cleaned = trim(preg_replace('/[\x00-\x1F\x7F]+/', ' ', $val) ?? $val);
                    if ($cleaned !== '') {
                        $entry[$field] = mb_substr($cleaned, 0, $maxLength);
                    }
                }
            }

            foreach ($integerFields as $field) {
                $val = $systemInfo[$field] ?? null;
                if (is_int($val) || (is_numeric($val) && (string) (int) $val === (string) $val)) {
                    $entry[$field] = max(0, (int) $val);
                }
            }

            $result[] = $entry;
        }

        return $result;
    }

    private function anonymizedNodeId(string $appKey, int $nodeId): string
    {
        return hash('sha256', $appKey.':node:'.$nodeId);
    }
}
