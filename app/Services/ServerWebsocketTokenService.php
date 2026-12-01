<?php

namespace App\Services;

use App\Models\Server;
use App\Models\ServerUser;
use Illuminate\Support\Carbon;
use InvalidArgumentException;
use JsonException;

class ServerWebsocketTokenService
{
    public const PERMISSION_CONTROL_REINSTALL = 'control.reinstall';

    /**
     * Normalize permissions to the daemon contract: ["*"] for full access, otherwise
     * granular keys only. Legacy umbrella keys (e.g. "power") are never forwarded.
     *
     * @param  array<int, string>  $permissions
     * @return list<string>
     */
    public static function daemonPermissions(array $permissions): array
    {
        if (in_array('*', $permissions, true)) {
            return ['*'];
        }

        $allowed = [...ServerUser::availablePermissions(), self::PERMISSION_CONTROL_REINSTALL];

        return array_values(array_unique(array_intersect($permissions, $allowed)));
    }

    /**
     * @param  list<string>  $permissions
     * @return array{expires_at: string, socket: string, token: string}
     */
    public function issue(Server $server, array $permissions = []): array
    {
        if ($server->isTransferring()) {
            throw new InvalidArgumentException(
                'The console is unavailable while this server is being transferred to another node.',
            );
        }

        $server->loadMissing('node.credential');

        $callbackToken = $server->node->credential?->daemon_callback_token;
        $daemonUuid = $server->node->daemon_uuid;

        if (! $callbackToken || ! $daemonUuid) {
            throw new InvalidArgumentException(
                'The websocket is not available for this server yet.',
            );
        }

        $expiresAt = Carbon::now()->addMinutes(15);
        $payload = [
            'daemon_uuid' => $daemonUuid,
            'exp' => $expiresAt->timestamp,
            'panel_version' => config('app.version'),
            'permissions' => self::daemonPermissions($permissions),
            'protocol_version' => (int) config('app.protocol_version'),
            'server_id' => $server->id,
        ];

        try {
            $payloadHex = bin2hex(json_encode($payload, JSON_THROW_ON_ERROR));
        } catch (JsonException $exception) {
            throw new InvalidArgumentException(
                'Failed to create the websocket token.',
                previous: $exception,
            );
        }

        $signature = hash_hmac('sha256', $payloadHex, $callbackToken);
        $socket = $server->node->daemonUrl(
            sprintf(
                '/api/daemon/servers/%d/ws?uuid=%s&panel_version=%s&protocol_version=%d',
                $server->id,
                rawurlencode($daemonUuid),
                rawurlencode((string) config('app.version')),
                (int) config('app.protocol_version'),
            ),
            websocket: true,
        );

        return [
            'expires_at' => $expiresAt->toIso8601String(),
            'socket' => $socket,
            'token' => sprintf('%s.%s', $payloadHex, $signature),
        ];
    }
}
