<?php

namespace App\Services;

use App\Models\Node;
use Illuminate\Support\Facades\Http;
use Throwable;

class NodeRemoteUpdateService
{
    public function __construct(
        private NodeConfigurationService $nodeConfigurationService,
    ) {}

    public function push(Node $targetNode, Node $configurationNode): bool
    {
        $targetNode->loadMissing('credential');
        $configurationNode->loadMissing('location');

        $callbackToken = $targetNode->credential?->daemon_callback_token;

        if (! $callbackToken || ! $targetNode->daemon_uuid) {
            return false;
        }

        try {
            $url = $targetNode->daemonUrl('/api/daemon/configuration/sync');

            $response = Http::timeout(5)
                ->withoutRedirecting()
                ->acceptJson()
                ->withToken($callbackToken)
                ->post($url, [
                    ...$this->nodeConfigurationService->configurationPayload(
                        $configurationNode,
                    ),
                    'panel_version' => config('app.version'),
                    'protocol_version' => config('app.protocol_version'),
                    'uuid' => $targetNode->daemon_uuid,
                ]);

            return $response->successful();
        } catch (Throwable) {
            return false;
        }
    }
}
