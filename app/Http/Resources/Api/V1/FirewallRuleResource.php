<?php

namespace App\Http\Resources\Api\V1;

use App\Models\FirewallRule;

class FirewallRuleResource
{
    /**
     * @return array<string, mixed>
     */
    public static function transform(FirewallRule $rule): array
    {
        return [
            'id' => $rule->id,
            'server_id' => $rule->server_id,
            'direction' => $rule->direction,
            'action' => $rule->action,
            'protocol' => $rule->protocol,
            'source' => $rule->source,
            'port_start' => $rule->port_start,
            'port_end' => $rule->port_end,
            'notes' => $rule->notes,
            'created_at' => $rule->created_at?->toIso8601String(),
            'updated_at' => $rule->updated_at?->toIso8601String(),
        ];
    }
}
