<?php

namespace App\Services;

use App\Models\Node;
use App\Models\Server;
use Illuminate\Http\Client\Response;
use Illuminate\Support\Facades\Http;
use Illuminate\Support\Facades\Log;
use Throwable;

class ServerRemoteUpdateService
{
    public function __construct(
        private ServerConfigurationService $serverConfigurationService,
    ) {}

    /**
     * @return array{content_type: string, contents: string, filename: string}|null
     */
    public function downloadInstallLog(Server $server): ?array
    {
        $server->loadMissing('node.credential');

        $callbackToken = $server->node->credential?->daemon_callback_token;
        $daemonUuid = $server->node->daemon_uuid;

        if (! $callbackToken || ! $daemonUuid) {
            return null;
        }

        try {
            $url = $server->node->daemonUrl(
                sprintf('/api/daemon/servers/%d/install-log', $server->id),
            );

            $response = Http::timeout(10)
                ->withoutRedirecting()
                ->accept('text/plain')
                ->withToken($callbackToken)
                ->get($url, [
                    'panel_version' => config('app.version'),
                    'protocol_version' => config('app.protocol_version'),
                    'uuid' => $daemonUuid,
                ]);

            if (! $response->successful()) {
                return null;
            }

            return [
                'content_type' => 'text/plain; charset=utf-8',
                'contents' => $response->body(),
                'filename' => sprintf('server-%d-install.log', $server->id),
            ];
        } catch (Throwable) {
            return null;
        }
    }

    public function push(
        Server $targetServer,
        ?Server $configurationServer = null,
    ): bool {
        $targetServer->loadMissing('node.credential');
        $configurationServer ??= $targetServer;
        $configurationServer->loadMissing([
            'allocation',
            'cargo',
            'node',
            'user',
        ]);

        $callbackToken =
            $targetServer->node->credential?->daemon_callback_token;
        $daemonUuid = $targetServer->node->daemon_uuid;

        if (! $callbackToken || ! $daemonUuid) {
            return false;
        }

        try {
            $url = $targetServer->node->daemonUrl('/api/daemon/servers/sync');

            $response = Http::timeout(5)
                ->withoutRedirecting()
                ->acceptJson()
                ->withToken($callbackToken)
                ->post($url, [
                    'panel_version' => config('app.version'),
                    'protocol_version' => config('app.protocol_version'),
                    'server' => $this->serverConfigurationService->payload(
                        $configurationServer,
                    ),
                    'uuid' => $daemonUuid,
                ]);

            return $response->successful();
        } catch (Throwable) {
            return false;
        }
    }

    /**
     * Removes the server from its node, including its containers and files.
     */
    public function delete(Server $server): bool
    {
        $server->loadMissing('node.credential');

        try {
            $response = $this->deleteFromNode($server->node, $server->id);
        } catch (Throwable) {
            return false;
        }

        if (! $response?->successful()) {
            return false;
        }

        if (! self::volumeWasPurged($response)) {
            Log::warning('skyportd kept the files of a deleted server; update skyportd on this node to remove them.', [
                'server_id' => $server->id,
                'node_id' => $server->node_id,
            ]);
        }

        return true;
    }

    /**
     * Asks a node to delete a server with its containers and files. Returns
     * null when the node cannot be addressed; network failures throw.
     */
    public function deleteFromNode(Node $node, int $serverId): ?Response
    {
        $node->loadMissing('credential');

        $callbackToken = $node->credential?->daemon_callback_token;
        $daemonUuid = $node->daemon_uuid;

        if (! $callbackToken || ! $daemonUuid) {
            return null;
        }

        return Http::timeout(15)
            ->withoutRedirecting()
            ->acceptJson()
            ->withToken($callbackToken)
            ->send('DELETE', $node->daemonUrl(sprintf('/api/daemon/servers/%d', $serverId)), [
                'json' => [
                    'panel_version' => config('app.version'),
                    'protocol_version' => config('app.protocol_version'),
                    'purge_volume' => true,
                    'uuid' => $daemonUuid,
                ],
            ]);
    }

    /**
     * Older skyportd releases ignore `purge_volume` and keep the files.
     */
    public static function volumeWasPurged(Response $response): bool
    {
        return $response->json('volume_purged') === true;
    }
}
