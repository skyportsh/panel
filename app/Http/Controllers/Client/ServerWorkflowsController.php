<?php

namespace App\Http\Controllers\Client;

use App\Http\Controllers\Client\Concerns\AuthorizesServerAccess;
use App\Http\Controllers\Controller;
use App\Http\Requests\Client\StoreWorkflowRequest;
use App\Http\Requests\Client\UpdateWorkflowRequest;
use App\Models\Server;
use App\Models\Workflow;
use Illuminate\Http\RedirectResponse;
use Illuminate\Http\Request;
use Illuminate\Support\Facades\Redirect;
use Inertia\Inertia;
use Inertia\Response;

class ServerWorkflowsController extends Controller
{
    use AuthorizesServerAccess;

    public function index(Request $request, Server $server): Response
    {
        $this->authorizeOwnerOrAdmin($request, $server, 'Only the server owner or an administrator can manage workflows.');

        $workflows = $server->workflows()
            ->orderByDesc('updated_at')
            ->get()
            ->map(fn (Workflow $w): array => [
                'id' => $w->id,
                'name' => $w->name,
                'enabled' => $w->enabled,
                'nodes' => $w->nodes,
                'edges' => $w->edges,
                'updated_at' => $w->updated_at?->toIso8601String(),
            ])
            ->all();

        return Inertia::render('server/workflows', [
            'server' => [
                'id' => $server->id,
                'name' => $server->name,
                'status' => $server->status,
            ],
            'workflows' => $workflows,
        ]);
    }

    public function store(StoreWorkflowRequest $request, Server $server): RedirectResponse
    {
        $this->authorizeOwnerOrAdmin($request, $server, 'Only the server owner or an administrator can manage workflows.');

        $validated = $request->validated();

        Workflow::query()->create([
            'server_id' => $server->id,
            'name' => $validated['name'],
            'nodes' => [],
            'edges' => [],
        ]);

        return Redirect::back()->with('success', 'Workflow created.');
    }

    public function update(UpdateWorkflowRequest $request, Server $server, Workflow $workflow): RedirectResponse
    {
        $this->authorizeOwnerOrAdmin($request, $server, 'Only the server owner or an administrator can manage workflows.');

        abort_unless($workflow->server_id === $server->id, 422);

        $validated = $request->validated();

        $workflow->update($validated);

        return Redirect::back()->with('success', 'Workflow saved.');
    }

    public function destroy(Request $request, Server $server, Workflow $workflow): RedirectResponse
    {
        $this->authorizeOwnerOrAdmin($request, $server, 'Only the server owner or an administrator can manage workflows.');

        abort_unless($workflow->server_id === $server->id, 422);

        $workflow->delete();

        return Redirect::back()->with('success', 'Workflow deleted.');
    }
}
