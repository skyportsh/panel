<?php

namespace App\Http\Controllers\Client;

use App\Http\Controllers\Client\Concerns\AuthorizesServerAccess;
use App\Http\Controllers\Controller;
use App\Models\Server;
use Illuminate\Http\JsonResponse;
use Illuminate\Http\Request;

class ServerTransferStatusController extends Controller
{
    use AuthorizesServerAccess;

    /**
     * Lightweight status polled by server pages while they are locked for a transfer.
     */
    public function __invoke(Request $request, Server $server): JsonResponse
    {
        $this->authorizeServerAccess($request, $server);

        $lockState = $server->transferLockState();

        return response()->json([
            'transferring' => $lockState !== null,
            'transfer' => $lockState,
        ]);
    }
}
