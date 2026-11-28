<?php

namespace App\Services\Database;

use App\Contracts\DatabaseProvisioner;
use App\Models\Server;
use App\Models\ServerDatabase;
use Illuminate\Support\Facades\Log;
use Illuminate\Support\Facades\Schema;
use Throwable;

class ServerDatabaseCleanupService
{
    public function dropAllForServer(Server $server): int
    {
        return $this->dropAllForServers([$server]);
    }

    /**
     * Best-effort drop remote databases across servers before SQL cascade deletion.
     *
     * @param  iterable<int, Server>  $servers
     */
    public function dropAllForServers(iterable $servers): int
    {
        if (! Schema::hasTable('server_databases') || ! Schema::hasTable('database_hosts')) {
            return 0;
        }

        $serverIds = [];

        foreach ($servers as $server) {
            $serverIds[] = $server->id;
        }

        if ($serverIds === []) {
            return 0;
        }

        $databases = ServerDatabase::query()
            ->with('host')
            ->whereIn('server_id', array_values(array_unique($serverIds)))
            ->orderBy('id')
            ->get();

        $failures = 0;

        foreach ($databases as $database) {
            if (! $database->host) {
                continue;
            }

            try {
                app(DatabaseProvisioner::class)->dropDatabase($database->host, $database);
            } catch (Throwable $exception) {
                $failures++;

                Log::warning('Failed to drop remote server database during cleanup.', [
                    'server_id' => $database->server_id,
                    'server_database_id' => $database->id,
                    'database_host_id' => $database->database_host_id,
                    'error' => $exception->getMessage(),
                ]);
            }
        }

        return $failures;
    }
}
