<?php

namespace App\Http\Middleware;

use App\Models\ApiKey;
use App\Models\UserActivity;
use App\Support\AuditContext;
use Closure;
use Illuminate\Http\Request;
use Illuminate\Support\Arr;
use Illuminate\Support\Str;
use Symfony\Component\HttpFoundation\Response;

class RecordUserActivity
{
    public function __construct(
        private AuditContext $auditContext,
    ) {}

    /**
     * Handle an incoming request.
     *
     * @param  Closure(Request): (Response)  $next
     */
    public function handle(Request $request, Closure $next): Response
    {
        $this->auditContext->reset();

        $user = $request->user();
        $impersonatorId = $request->hasSession()
            ? $request->session()->get('impersonator_id')
            : null;
        $response = $next($request);
        $recordedAudit = $this->auditContext->pull();

        if (
            ! $request->route() ||
            $request->route()->named('ignition.*') ||
            ! $this->shouldRecord($request)
        ) {
            return $response;
        }

        if ($request->route()->named('admin.stop-impersonating') && $request->user()?->exists) {
            $user = $request->user();
        }

        $user ??= $request->user();

        if (! $user || ! $user->exists) {
            return $response;
        }

        $isSessionRevoke = $request->route()->named('sessions.destroy')
            || $request->route()->named('api.v1.client.account.sessions.destroy');
        $routeParameters = Arr::where(
            $request->route()->parameters(),
            fn (mixed $value, string $key): bool => is_scalar($value)
                && ! ($isSessionRevoke && $key === 'session'),
        );

        $path = $isSessionRevoke
            ? ($request->route()->named('api.v1.client.account.sessions.destroy')
                ? '/api/v1/client/account/sessions/[redacted]'
                : '/settings/sessions/[redacted]')
            : '/'.$request->path();

        $query = Arr::except($request->query(), [
            'token',
            'secret',
            'password',
            'current_password',
            'password_confirmation',
            'api_key',
        ]);

        $context = [
            'full_url' => $isSessionRevoke
                ? $request->getSchemeAndHttpHost().$path
                : $request->url(),
            'query' => $query,
            'referer' => $request->headers->get('referer'),
            'route_parameters' => $routeParameters,
        ];

        $apiKey = $request->attributes->get('api_key');

        if ($apiKey instanceof ApiKey) {
            $context['api_key_id'] = $apiKey->id;
            $context['api_key_identifier'] = $apiKey->identifier;
            $context['api_key_type'] = $apiKey->type;
        }

        if ($impersonatorId !== null) {
            $context['impersonator_id'] = $impersonatorId;
        }

        $auditContext = $recordedAudit['context'];
        if ($auditContext !== []) {
            $context = array_merge($context, $auditContext);
        }

        $actionOverride = $recordedAudit['action'];

        UserActivity::query()->create([
            'user_id' => $user->id,
            'action' => is_string($actionOverride) && $actionOverride !== ''
                ? $actionOverride
                : $this->action($request),
            'route_name' => $request->route()->getName(),
            'method' => $request->method(),
            'path' => $path,
            'status_code' => $response->getStatusCode(),
            'user_agent' => $request->userAgent(),
            'context' => $context,
        ]);

        return $response;
    }

    private function shouldRecord(Request $request): bool
    {
        $routeName = $request->route()?->getName();

        if (! is_string($routeName) || $routeName === '') {
            return false;
        }

        // Skip read-only GET requests to avoid flooding the log
        if ($request->isMethod('GET')) {
            return false;
        }

        // Skip asset and debug routes
        if (Str::startsWith($routeName, ['debugbar.', 'horizon.', 'telescope.'])) {
            return false;
        }

        return true;
    }

    private function action(Request $request): string
    {
        $routeName = $request->route()?->getName();

        if (! is_string($routeName) || $routeName === '') {
            return sprintf('%s %s', $request->method(), '/'.$request->path());
        }

        return match ($routeName) {
            // Auth
            'login.store' => 'Logged in',
            'logout' => 'Logged out',
            'password.confirm.store' => 'Confirmed password',
            'profile.update' => 'Updated profile',
            'profile.destroy' => 'Deleted account',
            'two-factor.confirm' => 'Confirmed two-factor authentication',
            'two-factor.disable' => 'Disabled two-factor authentication',
            'two-factor.enable' => 'Enabled two-factor authentication',
            'two-factor.login.store' => 'Completed two-factor login',
            'two-factor.regenerate-recovery-codes' => 'Regenerated recovery codes',
            'user-password.update' => 'Changed password',
            'sessions.destroy' => 'Revoked session',
            'sessions.destroy-others' => 'Revoked other sessions',
            'passkeys.store' => 'Registered a passkey',
            'passkeys.destroy' => 'Deleted a passkey',
            'api-keys.store' => 'Created a Client API key',
            'api-keys.update' => 'Updated a Client API key',
            'api-keys.destroy' => 'Deleted a Client API key',

            // Admin: API Keys
            'admin.api-keys.store' => 'Created an Application API key',
            'admin.api-keys.update' => 'Updated an API key',
            'admin.api-keys.destroy' => 'Deleted an API key',
            'admin.api-keys.bulk-destroy' => 'Bulk deleted API keys',

            // Admin: Users
            'admin.users.store' => 'Created a user',
            'admin.users.update' => 'Updated a user',
            'admin.users.destroy' => 'Deleted a user',
            'admin.users.bulk-destroy' => 'Bulk deleted users',
            'admin.users.suspend' => 'Suspended a user',
            'admin.users.unsuspend' => 'Unsuspended a user',
            'admin.users.impersonate' => 'Started impersonating a user',
            'admin.stop-impersonating' => 'Stopped impersonating',

            // Admin: Servers
            'admin.servers.store' => 'Created a server',
            'admin.servers.update' => 'Updated a server',
            'admin.servers.update-startup' => 'Updated server startup overrides',
            'admin.servers.transfer' => 'Initiated server transfer',
            'admin.servers.transfer.cancel' => 'Cancelled server transfer',
            'admin.servers.destroy' => 'Deleted a server',
            'admin.servers.bulk-destroy' => 'Bulk deleted servers',
            'admin.servers.reinstall' => 'Reinstalled a server',

            // Admin: Nodes
            'admin.nodes.store' => 'Created a node',
            'admin.nodes.update' => 'Updated a node',
            'admin.nodes.destroy' => 'Deleted a node',
            'admin.nodes.bulk-destroy' => 'Bulk deleted nodes',
            'admin.nodes.configure-token' => 'Generated node configuration token',
            'admin.nodes.allocations.store' => 'Created node allocations',
            'admin.nodes.allocations.destroy' => 'Deleted a node allocation',
            'admin.nodes.allocations.bulk-destroy' => 'Bulk deleted node allocations',

            // Admin: Cargo
            'admin.cargo.store' => 'Created a cargo',
            'admin.cargo.update' => 'Updated a cargo',
            'admin.cargo.destroy' => 'Deleted a cargo',
            'admin.cargo.bulk-destroy' => 'Bulk deleted cargo',
            'admin.cargo.import' => 'Imported cargo',

            // Admin: Locations
            'admin.locations.store' => 'Created a location',
            'admin.locations.update' => 'Updated a location',
            'admin.locations.destroy' => 'Deleted a location',
            'admin.locations.bulk-destroy' => 'Bulk deleted locations',

            // Admin: Databases
            'admin.databases.store' => 'Created a database host',
            'admin.databases.update' => 'Updated a database host',
            'admin.databases.test' => 'Tested a database host connection',
            'admin.databases.destroy' => 'Deleted a database host',
            'admin.databases.bulk-destroy' => 'Bulk deleted database hosts',

            // Admin: Settings
            'admin.settings.update' => 'Updated panel settings',

            // Client: Server subusers
            'client.servers.users.store' => 'Added server subuser',
            'client.servers.users.update' => 'Updated server subuser permissions',
            'client.servers.users.destroy' => 'Removed server subuser',

            // Client: Server operations
            'client.servers.power' => 'Sent server power signal',
            'client.servers.settings.general.update' => 'Updated server name',
            'client.servers.settings.startup.update' => 'Updated server startup settings',
            'client.servers.backups.store' => 'Created server backup',
            'client.servers.backups.restore' => 'Restored server backup',
            'client.servers.backups.destroy' => 'Deleted server backup',
            'client.servers.databases.store' => 'Created server database',
            'client.servers.databases.rotate-password' => 'Rotated server database password',
            'client.servers.databases.destroy' => 'Deleted server database',
            'client.servers.allocations.store' => 'Added server allocation',
            'client.servers.allocations.primary.update' => 'Updated primary allocation',
            'client.servers.allocations.destroy' => 'Released server allocation',
            'client.servers.firewall.store' => 'Created firewall rule',
            'client.servers.firewall.destroy' => 'Deleted firewall rule',
            'client.servers.workflows.store' => 'Created server workflow',
            'client.servers.workflows.update' => 'Updated server workflow',
            'client.servers.workflows.destroy' => 'Deleted server workflow',
            'client.servers.interconnect.store' => 'Created server interconnect',
            'client.servers.interconnect.join' => 'Joined server interconnect',
            'client.servers.interconnect.leave' => 'Left server interconnect',
            'client.servers.interconnect.add-server' => 'Added server to interconnect',
            'client.servers.interconnect.remove-server' => 'Removed server from interconnect',
            'client.servers.interconnect.destroy' => 'Deleted server interconnect',
            'client.servers.files.contents.update' => 'Updated server file contents',
            'client.servers.files.store' => 'Created server file',
            'client.servers.files.directories.store' => 'Created server folder',
            'client.servers.files.destroy' => 'Deleted server files',
            'client.servers.files.rename' => 'Renamed server file',
            'client.servers.files.move' => 'Moved server files',
            'client.servers.files.copy' => 'Copied server files',
            'client.servers.files.permissions.update' => 'Updated server file permissions',
            'client.servers.files.archive' => 'Archived server files',
            'client.servers.files.extract' => 'Extracted server archive',
            'client.servers.files.upload' => 'Uploaded server file',

            default => Str::of($routeName)
                ->replace('.', ' ')
                ->replace('-', ' ')
                ->replace('_', ' ')
                ->title()
                ->toString(),
        };
    }
}
