<?php

namespace App\Http\Controllers\Admin;

use App\Contracts\DatabaseProvisioner;
use App\Http\Controllers\Controller;
use App\Http\Requests\Admin\StoreDatabaseHostRequest;
use App\Http\Requests\Admin\UpdateDatabaseHostRequest;
use App\Models\DatabaseHost;
use App\Models\Node;
use App\Models\ServerDatabase;
use Illuminate\Http\RedirectResponse;
use Illuminate\Http\Request;
use Illuminate\Pagination\LengthAwarePaginator;
use Illuminate\Support\Facades\DB;
use Illuminate\Support\Facades\Redirect;
use Illuminate\Support\Facades\Schema;
use Illuminate\Support\Str;
use Inertia\Inertia;
use Inertia\Response;
use Throwable;

class DatabaseHostsController extends Controller
{
    public function index(Request $request): Response
    {
        $search = $request->input('search', '');

        if (! Schema::hasTable('database_hosts')) {
            return Inertia::render('admin/databases', [
                'databaseHosts' => $this->emptyPaginator($request),
                'nodes' => [],
                'filters' => ['search' => $search],
            ]);
        }

        $hasServerDatabases = Schema::hasTable('server_databases');

        $query = DatabaseHost::query()->with('node:id,name');

        if ($hasServerDatabases) {
            $query->withCount('databases')
                ->with(['databases' => fn ($dbQuery) => $dbQuery
                    ->with('server:id,name')
                    ->orderBy('database'),
                ]);
        }

        $databaseHosts = $query
            ->when($search, function ($subQuery, string $term): void {
                $subQuery->where(function ($inner) use ($term): void {
                    $inner->where('name', 'like', "%{$term}%")
                        ->orWhere('host', 'like', "%{$term}%")
                        ->orWhere('username', 'like', "%{$term}%")
                        ->orWhereHas(
                            'node',
                            fn ($nodeQuery) => $nodeQuery->where('name', 'like', "%{$term}%"),
                        );
                });
            })
            ->orderByDesc('updated_at')
            ->paginate(10)
            ->through(fn (DatabaseHost $host): array => [
                'id' => $host->id,
                'name' => $host->name,
                'host' => $host->host,
                'port' => $host->port,
                'username' => $host->username,
                'max_databases' => $host->max_databases,
                'node_id' => $host->node_id,
                'node' => $host->node
                    ? [
                        'id' => $host->node->id,
                        'name' => $host->node->name,
                    ]
                    : null,
                'databases_count' => $hasServerDatabases ? (int) $host->databases_count : 0,
                'databases' => $hasServerDatabases
                    ? $host->databases->map(fn (ServerDatabase $db): array => [
                        'id' => $db->id,
                        'name' => $db->name,
                        'database' => $db->database,
                        'username' => $db->username,
                        'remote' => $db->remote,
                        'server' => $db->server
                            ? [
                                'id' => $db->server->id,
                                'name' => $db->server->name,
                            ]
                            : null,
                        'created_at' => $db->created_at?->toIso8601String(),
                    ])->all()
                    : [],
                'created_at' => $host->created_at?->toIso8601String(),
                'updated_at' => $host->updated_at?->toIso8601String(),
            ])
            ->withQueryString();

        $nodes = Schema::hasTable('nodes')
            ? Node::query()
                ->select(['id', 'name'])
                ->orderBy('name')
                ->get()
                ->map(fn (Node $node): array => [
                    'id' => $node->id,
                    'name' => $node->name,
                ])
                ->all()
            : [];

        return Inertia::render('admin/databases', [
            'databaseHosts' => $databaseHosts,
            'nodes' => $nodes,
            'filters' => [
                'search' => $search,
            ],
        ]);
    }

    public function store(StoreDatabaseHostRequest $request): RedirectResponse
    {
        DatabaseHost::query()->create($request->validated());

        return Redirect::back()->with('success', 'Database host created.');
    }

    public function update(
        UpdateDatabaseHostRequest $request,
        DatabaseHost $databaseHost,
    ): RedirectResponse {
        $validated = $request->validated();

        if (! isset($validated['password']) || $validated['password'] === null) {
            unset($validated['password']);
        }

        $databaseHost->update($validated);

        return Redirect::back()->with('success', 'Database host updated.');
    }

    public function testConnection(DatabaseHost $databaseHost): RedirectResponse
    {
        try {
            app(DatabaseProvisioner::class)->testConnection($databaseHost);
        } catch (Throwable $exception) {
            return Redirect::back()->withErrors([
                'host' => $exception->getMessage(),
            ]);
        }

        return Redirect::back()->with('success', 'Connection to database host succeeded.');
    }

    public function destroy(DatabaseHost $databaseHost): RedirectResponse
    {
        $blocked = DB::transaction(function () use ($databaseHost): bool {
            $locked = DatabaseHost::query()->lockForUpdate()->findOrFail($databaseHost->id);

            if ($locked->databases()->exists()) {
                return true;
            }

            $locked->delete();

            return false;
        });

        if ($blocked) {
            return Redirect::back()->withErrors([
                'host' => 'Cannot delete a database host that still has active server databases.',
            ]);
        }

        return Redirect::back()->with('success', 'Database host deleted.');
    }

    public function bulkDestroy(Request $request): RedirectResponse
    {
        $validated = $request->validate([
            'ids' => ['required', 'array', 'min:1'],
            'ids.*' => ['required', 'integer', 'exists:database_hosts,id'],
        ]);

        $ids = collect($validated['ids'])
            ->map(static fn (int|string $id): int => (int) $id)
            ->unique()
            ->sort()
            ->values()
            ->all();

        $blocked = DB::transaction(function () use ($ids): bool {
            $lockedHosts = DatabaseHost::query()
                ->whereIn('id', $ids)
                ->orderBy('id')
                ->lockForUpdate()
                ->get();

            foreach ($lockedHosts as $host) {
                if ($host->databases()->exists()) {
                    return true;
                }
            }

            DatabaseHost::query()->whereIn('id', $ids)->delete();

            return false;
        });

        if ($blocked) {
            return Redirect::back()->withErrors([
                'host' => 'Cannot delete database hosts that still have active server databases.',
            ]);
        }

        $count = count($ids);

        return Redirect::back()->with(
            'success',
            $count.' '.Str::plural('database host', $count).' deleted.',
        );
    }

    protected function emptyPaginator(Request $request): LengthAwarePaginator
    {
        return new LengthAwarePaginator(
            items: [],
            total: 0,
            perPage: 10,
            currentPage: $request->integer('page', 1),
        )->withQueryString();
    }
}
