<?php

namespace App\Listeners;

use App\Models\User;
use App\Services\ServerSubuserService;
use Illuminate\Auth\Events\Verified;

class LinkPendingServerInvitations
{
    public function __construct(private ServerSubuserService $subuserService) {}

    public function handle(Verified $event): void
    {
        if ($event->user instanceof User) {
            $this->subuserService->linkPendingInvitations($event->user);
        }
    }
}
