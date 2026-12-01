<?php

namespace App\Services;

use App\Models\Server;
use Illuminate\Support\Facades\Http;
use InvalidArgumentException;
use Throwable;

class ServerPowerService
{
    public function dispatch(Server $server, string $signal): Server
    {
        if ($server->isTransferring()) {
            throw new InvalidArgumentException(
                'This server is being transferred to another node. Power actions are unavailable until the transfer completes.',
            );
        }

        $server->loadMissing('node.credential');

        $callbackToken = $server->node->credential?->daemon_callback_token;
        $daemonUuid = $server->node->daemon_uuid;

        if (! $callbackToken || ! $daemonUuid) {
            throw new InvalidArgumentException(
                'Power controls are not available for this server yet.',
            );
        }

        $url = $server->node->daemonUrl(
            sprintf('/api/daemon/servers/%d/power', $server->id),
        );

        try {
            $response = Http::timeout(10)
                ->withoutRedirecting()
                ->acceptJson()
                ->withToken($callbackToken)
                ->post($url, [
                    'panel_version' => config('app.version'),
                    'protocol_version' => config('app.protocol_version'),
                    'signal' => $signal,
                    'uuid' => $daemonUuid,
                ]);
        } catch (Throwable) {
            throw new InvalidArgumentException(
                'Failed to contact the daemon for this server.',
            );
        }

        if (! $response->successful()) {
            $message = $response->json('message');

            throw new InvalidArgumentException(
                is_string($message) && $message !== ''
                    ? $message
                    : 'The daemon rejected the power action.',
            );
        }

        return $server->fresh() ?? $server;
    }
}
