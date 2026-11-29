<?php

namespace App\Http\Controllers\Api\V1\Client;

use App\Http\Controllers\Api\V1\Concerns\AuthorizesApiServerAccess;
use App\Http\Controllers\Api\V1\Concerns\FormatsApiResponses;
use App\Http\Controllers\Controller;
use App\Http\Requests\Client\StoreWorkflowRequest;
use App\Http\Requests\Client\UpdateWorkflowRequest;
use App\Http\Resources\Api\V1\WorkflowResource;
use App\Models\Server;
use App\Models\Workflow;
use Illuminate\Http\JsonResponse;
use Illuminate\Http\Request;
use Symfony\Component\HttpFoundation\Response;

class ServerWorkflowController extends Controller
{
    use AuthorizesApiServerAccess;
    use FormatsApiResponses;

    public function index(Request $request, Server $server): JsonResponse
    {
        $this->authorizeApiServerOwnerOrAdmin(
            $request,
            $server,
            'workflow.read',
            'Only the server owner or an administrator can manage workflows.',
        );

        $query = $server->workflows()->orderByDesc('id');

        return $this->collectionResponse(
            $this->paginateQuery($query, $request),
            'workflow',
            fn (Workflow $workflow): array => WorkflowResource::transform($workflow),
        );
    }

    public function store(StoreWorkflowRequest $request, Server $server): JsonResponse
    {
        $this->authorizeApiServerOwnerOrAdmin(
            $request,
            $server,
            'workflow.create',
            'Only the server owner or an administrator can manage workflows.',
        );

        $workflow = Workflow::query()->create([
            'server_id' => $server->id,
            'name' => $request->validated('name'),
            'nodes' => [],
            'edges' => [],
        ]);

        return $this->resourceResponse(
            'workflow',
            WorkflowResource::transform($workflow),
            Response::HTTP_CREATED,
        );
    }

    public function show(Request $request, Server $server, Workflow $workflow): JsonResponse
    {
        $this->authorizeApiServerOwnerOrAdmin(
            $request,
            $server,
            'workflow.read',
            'Only the server owner or an administrator can manage workflows.',
        );

        abort_unless($workflow->server_id === $server->id, Response::HTTP_NOT_FOUND, 'The requested workflow could not be found.');

        return $this->resourceResponse('workflow', WorkflowResource::transform($workflow));
    }

    public function update(UpdateWorkflowRequest $request, Server $server, Workflow $workflow): JsonResponse
    {
        $this->authorizeApiServerOwnerOrAdmin(
            $request,
            $server,
            'workflow.update',
            'Only the server owner or an administrator can manage workflows.',
        );

        abort_unless($workflow->server_id === $server->id, Response::HTTP_NOT_FOUND, 'The requested workflow could not be found.');

        $workflow->update($request->validated());

        return $this->resourceResponse('workflow', WorkflowResource::transform($workflow->fresh() ?? $workflow));
    }

    public function destroy(Request $request, Server $server, Workflow $workflow): JsonResponse
    {
        $this->authorizeApiServerOwnerOrAdmin(
            $request,
            $server,
            'workflow.delete',
            'Only the server owner or an administrator can manage workflows.',
        );

        abort_unless($workflow->server_id === $server->id, Response::HTTP_NOT_FOUND, 'The requested workflow could not be found.');

        $workflow->delete();

        return $this->emptyResponse();
    }
}
