<?php

namespace App\Services;

use App\Jobs\CleanupTransferSource;
use App\Models\Node;
use App\Models\NodeCredential;
use App\Models\Server;
use App\Models\ServerTransfer;
use Illuminate\Support\Carbon;
use InvalidArgumentException;

class NodeHeartbeatService
{
    public function __construct(
        private NodeConfigurationService $nodeConfigurationService,
        private PanelVersionService $panelVersionService,
        private ServerRemoteUpdateService $serverRemoteUpdateService,
    ) {}

    /**
     * @return array{
     *     configuration: array{
     *         daemon_port: int,
     *         fqdn: string,
     *         location_country: string,
     *         location_name: string,
     *         name: string,
     *         sftp_port: int,
     *         updated_at: string,
     *         use_ssl: bool
     *     },
     *     node: Node
     * }
     */
    public function record(string $daemonSecret, array $payload): array
    {
        $credential = NodeCredential::query()
            ->with('node.location')
            ->where('daemon_secret_hash', hash('sha256', $daemonSecret))
            ->first();

        if (! $credential || ! $credential->node) {
            throw new InvalidArgumentException('The daemon secret is invalid.');
        }

        $this->panelVersionService->ensureCompatible((int) $payload['protocol_version']);

        $node = $credential->node;

        if ($node->daemon_uuid && $node->daemon_uuid !== $payload['uuid']) {
            throw new InvalidArgumentException(
                'The daemon identity does not match this node.',
            );
        }

        $updates = [
            'status' => 'online',
            'daemon_version' => $payload['version'],
            'last_seen_at' => Carbon::now(),
        ];

        $systemInfo = $this->extractSystemInfo($payload['system'] ?? null);
        if ($systemInfo !== null) {
            $updates['system_info'] = $systemInfo;
        }

        $node
            ->forceFill($updates)
            ->save();

        $node = $node->fresh(['location']) ?? $node;

        $this->retryPendingTransferCleanups($node);

        $serverIds = Server::query()
            ->where('node_id', $node->id)
            ->pluck('id')
            ->all();

        return [
            'configuration' => $this->nodeConfigurationService->configurationPayload(
                $node,
            ),
            'node' => $node,
            'server_ids' => $serverIds,
        ];
    }

    /**
     * A node that was unreachable when a server left it gets its cleanup
     * retried once it reports back (at most every few minutes per transfer).
     */
    private function retryPendingTransferCleanups(Node $node): void
    {
        ServerTransfer::query()
            ->where('source_node_id', $node->id)
            ->where('status', 'completed')
            ->whereNull('source_cleaned_at')
            ->where('updated_at', '<=', Carbon::now()->subMinutes(5))
            ->where('created_at', '>=', Carbon::now()->subDays(30))
            ->pluck('id')
            ->each(fn (int $transferId) => CleanupTransferSource::dispatch($transferId));
    }

    /**
     * Extract allowlisted host and Docker metadata from a daemon heartbeat payload.
     *
     * @return array<string, int|string>|null
     */
    private function extractSystemInfo(mixed $system): ?array
    {
        if (! is_array($system)) {
            return null;
        }

        $stringKeys = [
            'os' => 128,
            'kernel_version' => 128,
            'arch' => 64,
            'docker_version' => 128,
            'cgroup_driver' => 64,
            'cgroup_version' => 32,
            'storage_driver' => 64,
        ];

        $integerKeys = [
            'cpu_threads',
            'memory_mb',
            'containers_running',
            'containers_stopped',
            'containers_total',
        ];

        $extracted = [];

        foreach ($stringKeys as $key => $maxLength) {
            $value = $system[$key] ?? null;
            if (is_string($value) && trim($value) !== '') {
                $extracted[$key] = mb_substr(trim($value), 0, $maxLength);
            }
        }

        foreach ($integerKeys as $key) {
            $value = $system[$key] ?? null;
            if (is_int($value) || (is_numeric($value) && (string) (int) $value === (string) $value)) {
                $extracted[$key] = max(0, (int) $value);
            }
        }

        return $extracted === [] ? null : $extracted;
    }
}
