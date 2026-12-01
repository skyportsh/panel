<?php

namespace App\Http\Controllers\Api\V1\Client;

use App\Http\Controllers\Api\V1\Concerns\AuthorizesApiServerAccess;
use App\Http\Controllers\Api\V1\Concerns\FormatsApiResponses;
use App\Http\Controllers\Controller;
use App\Http\Requests\Client\StoreFirewallRuleRequest;
use App\Http\Resources\Api\V1\FirewallRuleResource;
use App\Models\FirewallRule;
use App\Models\Server;
use App\Models\ServerUser;
use App\Services\ServerRemoteUpdateService;
use Illuminate\Http\JsonResponse;
use Illuminate\Http\Request;
use Symfony\Component\HttpFoundation\Response;

class ServerFirewallController extends Controller
{
    use AuthorizesApiServerAccess;
    use FormatsApiResponses;

    public function __construct(
        private ServerRemoteUpdateService $serverRemoteUpdateService,
    ) {}

    public function index(Request $request, Server $server): JsonResponse
    {
        $this->authorizeApiServerAccess($request, $server, ServerUser::PERMISSION_FIREWALL_READ);

        $query = $server->firewallRules()->orderByDesc('id');

        return $this->collectionResponse(
            $this->paginateQuery($query, $request),
            'firewall_rule',
            fn (FirewallRule $rule): array => FirewallRuleResource::transform($rule),
        );
    }

    public function store(StoreFirewallRuleRequest $request, Server $server): JsonResponse
    {
        $this->authorizeApiServerAccess($request, $server, ServerUser::PERMISSION_FIREWALL_CREATE);

        /** @var FirewallRule $rule */
        $rule = $server->firewallRules()->create($request->validated());

        $synced = $this->serverRemoteUpdateService->push($server->fresh() ?? $server);

        return $this->resourceResponse(
            'firewall_rule',
            FirewallRuleResource::transform($rule),
            Response::HTTP_CREATED,
            ['daemon_synced' => $synced],
        );
    }

    public function destroy(Request $request, Server $server, FirewallRule $rule): JsonResponse
    {
        $this->authorizeApiServerAccess($request, $server, ServerUser::PERMISSION_FIREWALL_DELETE);

        abort_unless(
            $rule->server_id === $server->id,
            Response::HTTP_NOT_FOUND,
            'The requested firewall rule could not be found.',
        );

        $rule->delete();

        $this->serverRemoteUpdateService->push($server->fresh() ?? $server);

        return $this->emptyResponse();
    }
}
