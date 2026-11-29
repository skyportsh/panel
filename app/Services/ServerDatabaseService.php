<?php

namespace App\Services;

use App\Contracts\DatabaseProvisioner;
use App\Models\DatabaseHost;
use App\Models\Server;
use App\Models\ServerDatabase;
use Illuminate\Support\Facades\DB;
use Illuminate\Support\Facades\Log;
use Illuminate\Support\Str;
use Illuminate\Validation\ValidationException;
use Throwable;

class ServerDatabaseService
{
    /**
     * @param  array{database: string, database_host_id: int|string, remote: string}  $validated
     */
    public function create(Server $server, array $validated): ServerDatabase
    {
        $plainPassword = Str::password(24, letters: true, numbers: true, symbols: false);

        $result = DB::transaction(function () use ($server, $validated, $plainPassword): array {
            $lockedServer = Server::query()->lockForUpdate()->findOrFail($server->id);

            if ($lockedServer->database_limit <= 0) {
                return [
                    'field' => 'database',
                    'error' => 'Databases are disabled for this server.',
                    'database' => null,
                    'host' => null,
                ];
            }

            $currentCount = $lockedServer->databases()->count();

            if ($currentCount >= $lockedServer->database_limit) {
                return [
                    'field' => 'database',
                    'error' => "You have reached the database limit of {$lockedServer->database_limit}.",
                    'database' => null,
                    'host' => null,
                ];
            }

            $lockedHost = DatabaseHost::query()
                ->lockForUpdate()
                ->find((int) $validated['database_host_id']);

            if (
                ! $lockedHost
                || ($lockedHost->node_id !== null && $lockedHost->node_id !== $lockedServer->node_id)
            ) {
                return [
                    'field' => 'database_host_id',
                    'error' => 'The selected database host is not available for this server.',
                    'database' => null,
                    'host' => null,
                ];
            }

            $hostDatabaseCount = $lockedHost->databases()->count();

            if (! $lockedHost->hasCapacity($hostDatabaseCount)) {
                return [
                    'field' => 'database_host_id',
                    'error' => 'The selected database host has reached its maximum database capacity.',
                    'database' => null,
                    'host' => null,
                ];
            }

            $fullDatabaseName = sprintf('s%d_%s', $lockedServer->id, $validated['database']);

            if (strlen($fullDatabaseName) > 64) {
                return [
                    'field' => 'database',
                    'error' => 'The prefixed database name exceeds the 64-character limit.',
                    'database' => null,
                    'host' => null,
                ];
            }

            $nameExists = ServerDatabase::query()
                ->where('database_host_id', $lockedHost->id)
                ->where('database', $fullDatabaseName)
                ->exists();

            if ($nameExists) {
                return [
                    'field' => 'database',
                    'error' => 'A database with that name already exists on the selected host.',
                    'database' => null,
                    'host' => null,
                ];
            }

            $username = $this->generateUniqueUsername($lockedServer->id, $lockedHost->id);

            $database = ServerDatabase::query()->create([
                'server_id' => $lockedServer->id,
                'database_host_id' => $lockedHost->id,
                'name' => $validated['database'],
                'database' => $fullDatabaseName,
                'username' => $username,
                'remote' => $validated['remote'],
                'password' => $plainPassword,
            ]);

            return [
                'field' => null,
                'error' => null,
                'database' => $database,
                'host' => $lockedHost,
            ];
        });

        if ($result['error'] !== null) {
            throw ValidationException::withMessages([
                (string) $result['field'] => $result['error'],
            ]);
        }

        /** @var ServerDatabase $database */
        $database = $result['database'];
        /** @var DatabaseHost $host */
        $host = $result['host'];

        try {
            app(DatabaseProvisioner::class)->createDatabase($host, $database, $plainPassword);
        } catch (Throwable $exception) {
            $database->delete();

            Log::warning('Failed to provision server database on remote host.', [
                'server_id' => $server->id,
                'database_host_id' => $host->id,
                'database' => $database->database,
                'error' => $exception->getMessage(),
            ]);

            throw ValidationException::withMessages([
                'database' => 'Could not create the database on the host. Please contact an administrator.',
            ]);
        }

        return $database->load('host:id,name,host,port');
    }

    public function rotatePassword(Server $server, ServerDatabase $database): ServerDatabase
    {
        abort_unless($database->server_id === $server->id, 422, 'This database does not belong to this server.');

        $database->loadMissing('host');

        if (! $database->host) {
            throw ValidationException::withMessages([
                'database' => 'The database host for this database could not be found.',
            ]);
        }

        $newPassword = Str::password(24, letters: true, numbers: true, symbols: false);

        try {
            app(DatabaseProvisioner::class)->rotatePassword($database->host, $database, $newPassword);
        } catch (Throwable $exception) {
            Log::warning('Failed to rotate server database password on remote host.', [
                'server_id' => $server->id,
                'server_database_id' => $database->id,
                'database_host_id' => $database->database_host_id,
                'error' => $exception->getMessage(),
            ]);

            throw ValidationException::withMessages([
                'database' => 'Could not rotate the database password. Please contact an administrator.',
            ]);
        }

        return DB::transaction(function () use ($server, $database, $newPassword): ServerDatabase {
            $locked = ServerDatabase::query()->lockForUpdate()->findOrFail($database->id);
            abort_unless($locked->server_id === $server->id, 422, 'This database does not belong to this server.');

            $locked->update(['password' => $newPassword]);

            return $locked->load('host:id,name,host,port');
        });
    }

    public function delete(Server $server, ServerDatabase $database): void
    {
        abort_unless($database->server_id === $server->id, 422, 'This database does not belong to this server.');

        $database->loadMissing('host');

        if ($database->host) {
            try {
                app(DatabaseProvisioner::class)->dropDatabase($database->host, $database);
            } catch (Throwable $exception) {
                Log::warning('Failed to drop server database from remote host.', [
                    'server_id' => $server->id,
                    'server_database_id' => $database->id,
                    'database_host_id' => $database->database_host_id,
                    'error' => $exception->getMessage(),
                ]);

                throw ValidationException::withMessages([
                    'database' => 'Could not remove the database from the host. Please contact an administrator.',
                ]);
            }
        }

        DB::transaction(function () use ($server, $database): void {
            $locked = ServerDatabase::query()->lockForUpdate()->findOrFail($database->id);
            abort_unless($locked->server_id === $server->id, 422, 'This database does not belong to this server.');

            $locked->delete();
        });
    }

    private function generateUniqueUsername(int $serverId, int $hostId): string
    {
        for ($attempt = 0; $attempt < 5; $attempt++) {
            $candidate = 'u'.$serverId.'_'.Str::lower(Str::random(10));
            $exists = ServerDatabase::query()
                ->where('database_host_id', $hostId)
                ->where('username', $candidate)
                ->exists();

            if (! $exists) {
                return $candidate;
            }
        }

        return 'u'.$serverId.'_'.Str::lower(Str::random(12));
    }
}
