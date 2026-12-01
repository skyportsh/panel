<?php

namespace App\Http\Requests\Client\Concerns;

use App\Models\ApiKey;
use App\Models\Server;
use App\Models\ServerUser;

trait AuthorizesClientServerRequest
{
    /**
     * Enforce server access for web sessions and Client API keys prior to validation.
     */
    protected function authorizeClientServerPermission(string $permission): bool
    {
        $user = $this->user();
        $server = $this->route('server');

        if ($user === null || ! $server instanceof Server) {
            return false;
        }

        if (! $this->apiKeyAllowsServerAndPermission($server, $permission)) {
            return false;
        }

        if ($user->is_admin || $server->user_id === $user->id) {
            return true;
        }

        $serverUser = ServerUser::query()
            ->where('server_id', $server->id)
            ->where('user_id', $user->id)
            ->first();

        return $serverUser !== null && $serverUser->hasPermission($permission);
    }

    /**
     * Enforce server owner/admin requirement plus Client API key scope & permission prior to validation.
     */
    protected function authorizeClientServerOwnerOrAdmin(string $apiPermission): bool
    {
        $user = $this->user();
        $server = $this->route('server');

        if ($user === null || ! $server instanceof Server) {
            return false;
        }

        if (! ($user->is_admin || $server->user_id === $user->id)) {
            return false;
        }

        return $this->apiKeyAllowsServerAndPermission($server, $apiPermission);
    }

    protected function apiKeyAllowsServerAndPermission(Server $server, string $permission): bool
    {
        /** @var ApiKey|null $apiKey */
        $apiKey = $this->attributes->get('api_key');

        if (! $apiKey instanceof ApiKey) {
            return true;
        }

        return $apiKey->type === ApiKey::TYPE_CLIENT
            && $apiKey->allowsServer($server->id)
            && $apiKey->hasPermission($permission);
    }
}
