<?php

namespace App\Http\Resources\Api\V1;

use App\Models\UserActivity;
use Illuminate\Support\Arr;

class ActivityResource
{
    /**
     * @return array<string, mixed>
     */
    public static function transform(UserActivity $activity, bool $redactAdminAudit = true): array
    {
        $context = $activity->context ?? [];

        if ($redactAdminAudit) {
            $context = Arr::except($context, [
                'admin_audit',
                'target_user_id',
                'account_matched',
            ]);
        }

        $payload = [
            'id' => $activity->id,
            'action' => $activity->action,
            'route_name' => $activity->route_name,
            'method' => $activity->method,
            'path' => $activity->path,
            'status_code' => $activity->status_code,
            'user_agent' => $activity->user_agent,
            'context' => $context,
            'created_at' => $activity->created_at?->toIso8601String(),
        ];

        if (! $redactAdminAudit && $activity->relationLoaded('user')) {
            $payload['user'] = $activity->user !== null ? [
                'id' => $activity->user->id,
                'name' => $activity->user->name,
                'email' => $activity->user->email,
            ] : null;
        }

        return $payload;
    }
}
