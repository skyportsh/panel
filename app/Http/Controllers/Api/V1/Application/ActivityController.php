<?php

namespace App\Http\Controllers\Api\V1\Application;

use App\Http\Controllers\Api\V1\Concerns\FormatsApiResponses;
use App\Http\Controllers\Controller;
use App\Http\Resources\Api\V1\ActivityResource;
use App\Models\UserActivity;
use Illuminate\Http\JsonResponse;
use Illuminate\Http\Request;

class ActivityController extends Controller
{
    use FormatsApiResponses;

    public function index(Request $request): JsonResponse
    {
        $search = $request->string('search')->value();
        $type = $request->string('type')->value();

        $query = UserActivity::query()
            ->with('user:id,name,email')
            ->when($request->filled('user_id'), fn ($q) => $q->where('user_id', $request->integer('user_id')))
            ->when($search !== '', function ($q) use ($search): void {
                $q->where(function ($inner) use ($search): void {
                    $inner->where('action', 'like', "%{$search}%")
                        ->orWhere('path', 'like', "%{$search}%")
                        ->orWhere('method', 'like', "%{$search}%")
                        ->orWhereHas(
                            'user',
                            fn ($userQuery) => $userQuery
                                ->where('name', 'like', "%{$search}%")
                                ->orWhere('email', 'like', "%{$search}%"),
                        );
                });
            })
            ->when($type !== '' && $type !== 'all', fn ($q) => match ($type) {
                'admin' => $q->where('route_name', 'like', 'admin.%')->orWhere('route_name', 'like', 'api.v1.application.%'),
                'api' => $q->where('route_name', 'like', 'api.v1.%'),
                'auth' => $q->whereIn('route_name', [
                    'login.store', 'logout', 'password.confirm.store',
                    'two-factor.confirm', 'two-factor.disable', 'two-factor.enable',
                    'two-factor.login.store', 'two-factor.regenerate-recovery-codes',
                    'passkeys.store', 'passkeys.destroy',
                ]),
                'account' => $q->whereIn('route_name', [
                    'profile.update', 'profile.destroy', 'user-password.update',
                ]),
                'subusers' => $q->whereIn('route_name', [
                    'client.servers.users.store',
                    'client.servers.users.update',
                    'client.servers.users.destroy',
                    'api.v1.client.servers.users.store',
                    'api.v1.client.servers.users.update',
                    'api.v1.client.servers.users.destroy',
                ]),
                'server' => $q->where('route_name', 'like', 'client.%')->orWhere('route_name', 'like', 'api.v1.client.servers.%'),
                default => $q,
            })
            ->orderByDesc('id');

        return $this->collectionResponse(
            $this->paginateQuery($query, $request),
            'activity',
            fn (UserActivity $activity): array => ActivityResource::transform($activity, false),
        );
    }
}
