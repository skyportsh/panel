<?php

namespace App\Http\Controllers\Client;

use App\Http\Controllers\Client\Concerns\AuthorizesServerAccess;
use App\Http\Controllers\Controller;
use App\Http\Requests\Client\StoreServerDatabaseRequest;
use App\Models\DatabaseHost;
use App\Models\Server;
use App\Models\ServerDatabase;
use App\Models\ServerUser;
use App\Services\ServerDatabaseService;
use Illuminate\Http\RedirectResponse;
use Illuminate\Http\Request;
use Illuminate\Support\Facades\Redirect;
use Inertia\Inertia;
use Inertia\Response;

class ServerDatabasesController extends Controller
{
    use AuthorizesServerAccess;

    public function __construct(
        private ServerDatabaseService $serverDatabaseService,
    ) {}

    public function index(Request $request, Server $server): Response
    {
        $this->authorizeServerAccess($request, $server, ServerUser::PERMISSION_DATABASE_READ);

        $canViewPassword = $this->hasServerPermission(
            $request,
            $server,
            ServerUser::PERMISSION_DATABASE_VIEW_PASSWORD,
        );

        $databases = $server->databases()
            ->with('host:id,name,host,port')
            ->orderBy('database')
            ->get()
            ->map(fn (ServerDatabase $database): array => [
                'id' => $database->id,
                'name' => $database->name,
                'database' => $database->database,
                'username' => $database->username,
                'remote' => $database->remote,
                'password' => $canViewPassword ? $database->password : null,
                'host' => $database->host
                    ? [
                        'id' => $database->host->id,
                        'name' => $database->host->name,
                        'host' => $database->host->host,
                        'port' => $database->host->port,
                    ]
                    : null,
                'created_at' => $database->created_at?->toIso8601String(),
            ])
            ->all();

        $hosts = DatabaseHost::query()
            ->where(function ($query) use ($server): void {
                $query->whereNull('node_id')
                    ->orWhere('node_id', $server->node_id);
            })
            ->withCount('databases')
            ->orderBy('name')
            ->get()
            ->map(fn (DatabaseHost $host): array => [
                'id' => $host->id,
                'name' => $host->name,
                'host' => $host->host,
                'port' => $host->port,
                'max_databases' => $host->max_databases,
                'databases_count' => (int) $host->databases_count,
                'has_capacity' => $host->hasCapacity((int) $host->databases_count),
            ])
            ->all();

        return Inertia::render('server/databases', [
            'server' => [
                'id' => $server->id,
                'name' => $server->name,
                'status' => $server->status,
                'node_id' => $server->node_id,
                'database_limit' => $server->database_limit,
            ],
            'databases' => $databases,
            'hosts' => $hosts,
            'canViewPassword' => $canViewPassword,
        ]);
    }

    public function store(StoreServerDatabaseRequest $request, Server $server): RedirectResponse
    {
        $this->authorizeServerAccess($request, $server, ServerUser::PERMISSION_DATABASE_CREATE);

        $this->serverDatabaseService->create($server, $request->validated());

        return Redirect::back()->with('success', 'Database created.');
    }

    public function rotatePassword(
        Request $request,
        Server $server,
        ServerDatabase $database,
    ): RedirectResponse {
        $this->authorizeServerAccess($request, $server, ServerUser::PERMISSION_DATABASE_UPDATE);

        $this->serverDatabaseService->rotatePassword($server, $database);

        return Redirect::back()->with('success', 'Database password rotated.');
    }

    public function destroy(
        Request $request,
        Server $server,
        ServerDatabase $database,
    ): RedirectResponse {
        $this->authorizeServerAccess($request, $server, ServerUser::PERMISSION_DATABASE_DELETE);

        $this->serverDatabaseService->delete($server, $database);

        return Redirect::back()->with('success', 'Database deleted.');
    }
}
