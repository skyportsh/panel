<?php

namespace App\Services;

use App\Models\Server;
use Illuminate\Support\Facades\Http;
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

    public function delete(Server $server): bool
    {
        $server->loadMissing('node.credential');

        $callbackToken = $server->node->credential?->daemon_callback_token;
        $daemonUuid = $server->node->daemon_uuid;

        if (! $callbackToken || ! $daemonUuid) {
            return false;
        }

        try {
            $url = $server->node->daemonUrl(
                sprintf('/api/daemon/servers/%d', $server->id),
            );

            $response = Http::timeout(5)
                ->withoutRedirecting()
                ->acceptJson()
                ->withToken($callbackToken)
                ->send('DELETE', $url, [
                    'json' => [
                        'panel_version' => config('app.version'),
                        'protocol_version' => config('app.protocol_version'),
                        'uuid' => $daemonUuid,
                    ],
                ]);

            return $response->successful();
        } catch (Throwable) {
            return false;
        }
    }
}
