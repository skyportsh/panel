<?php

namespace App\Http\Resources\Api\V1;

use App\Models\Workflow;

class WorkflowResource
{
    /**
     * @return array<string, mixed>
     */
    public static function transform(Workflow $workflow): array
    {
        return [
            'id' => $workflow->id,
            'server_id' => $workflow->server_id,
            'name' => $workflow->name,
            'enabled' => $workflow->enabled,
            'nodes' => $workflow->nodes ?? [],
            'edges' => $workflow->edges ?? [],
            'created_at' => $workflow->created_at?->toIso8601String(),
            'updated_at' => $workflow->updated_at?->toIso8601String(),
        ];
    }
}
