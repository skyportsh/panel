<?php

use App\Http\Controllers\Api\V1\Application\ActivityController as AppActivityController;
use App\Http\Controllers\Api\V1\Application\ApiKeyController as AppApiKeyController;
use App\Http\Controllers\Api\V1\Application\CargoController as AppCargoController;
use App\Http\Controllers\Api\V1\Application\DatabaseHostController as AppDatabaseHostController;
use App\Http\Controllers\Api\V1\Application\DepotController as AppDepotController;
use App\Http\Controllers\Api\V1\Application\LocationController as AppLocationController;
use App\Http\Controllers\Api\V1\Application\NodeAllocationController as AppNodeAllocationController;
use App\Http\Controllers\Api\V1\Application\NodeController as AppNodeController;
use App\Http\Controllers\Api\V1\Application\OverviewController as AppOverviewController;
use App\Http\Controllers\Api\V1\Application\ServerAllocationController as AppServerAllocationController;
use App\Http\Controllers\Api\V1\Application\ServerController as AppServerController;
use App\Http\Controllers\Api\V1\Application\SettingController as AppSettingController;
use App\Http\Controllers\Api\V1\Application\UserController as AppUserController;
use App\Http\Controllers\Api\V1\Client\AccountApiKeyController;
use App\Http\Controllers\Api\V1\Client\AccountController;
use App\Http\Controllers\Api\V1\Client\PermissionController;
use App\Http\Controllers\Api\V1\Client\ServerAllocationController;
use App\Http\Controllers\Api\V1\Client\ServerBackupController;
use App\Http\Controllers\Api\V1\Client\ServerController;
use App\Http\Controllers\Api\V1\Client\ServerDatabaseController;
use App\Http\Controllers\Api\V1\Client\ServerFileController;
use App\Http\Controllers\Api\V1\Client\ServerFirewallController;
use App\Http\Controllers\Api\V1\Client\ServerInterconnectController;
use App\Http\Controllers\Api\V1\Client\ServerSettingController;
use App\Http\Controllers\Api\V1\Client\ServerUserController;
use App\Http\Controllers\Api\V1\Client\ServerWorkflowController;
use App\Http\Controllers\ApiDocsController;
use App\Http\Middleware\ApiSecurityHeaders;
use App\Http\Middleware\RecordUserActivity;
use Illuminate\Support\Facades\Route;

Route::prefix('v1')
    ->name('api.v1.')
    ->middleware([ApiSecurityHeaders::class])
    ->group(function (): void {
        Route::middleware('throttle:api-docs')->group(function (): void {
            Route::get('health', [ApiDocsController::class, 'health'])->name('health');
            Route::get('openapi.json', [ApiDocsController::class, 'schema'])->name('openapi');
        });

        /*
        |----------------------------------------------------------------------
        | Client API (/api/v1/client/*)
        |----------------------------------------------------------------------
        */
        Route::prefix('client')
            ->name('client.')
            ->middleware(['api.auth:client', 'throttle:api-v1', RecordUserActivity::class])
            ->group(function (): void {
                Route::get('permissions', [PermissionController::class, 'index'])
                    ->name('permissions.index');

                // Account & Personal API Keys
                Route::get('account', [AccountController::class, 'show'])
                    ->middleware('api.permission:account.read')
                    ->name('account.show');
                Route::patch('account', [AccountController::class, 'update'])
                    ->middleware('api.permission:account.update')
                    ->name('account.update');
                Route::put('account/password', [AccountController::class, 'updatePassword'])
                    ->middleware('api.permission:account.password')
                    ->name('account.password.update');
                Route::get('account/activity', [AccountController::class, 'activity'])
                    ->middleware('api.permission:account.activity.read')
                    ->name('account.activity.index');
                Route::get('account/sessions', [AccountController::class, 'sessions'])
                    ->middleware('api.permission:account.sessions.read')
                    ->name('account.sessions.index');
                Route::delete('account/sessions/{session}', [AccountController::class, 'destroySession'])
                    ->middleware('api.permission:account.sessions.delete')
                    ->name('account.sessions.destroy');

                Route::get('account/api-keys', [AccountApiKeyController::class, 'index'])
                    ->middleware('api.permission:account.api_keys.read')
                    ->name('account.api-keys.index');
                Route::post('account/api-keys', [AccountApiKeyController::class, 'store'])
                    ->middleware('api.permission:account.api_keys.create')
                    ->name('account.api-keys.store');
                Route::get('account/api-keys/{apiKey}', [AccountApiKeyController::class, 'show'])
                    ->middleware('api.permission:account.api_keys.read')
                    ->name('account.api-keys.show');
                Route::patch('account/api-keys/{apiKey}', [AccountApiKeyController::class, 'update'])
                    ->middleware('api.permission:account.api_keys.update')
                    ->name('account.api-keys.update');
                Route::delete('account/api-keys/{apiKey}', [AccountApiKeyController::class, 'destroy'])
                    ->middleware('api.permission:account.api_keys.delete')
                    ->name('account.api-keys.destroy');

                // Servers Overview, WebSocket & Power
                Route::get('servers', [ServerController::class, 'index'])
                    ->middleware('api.permission:server.read')
                    ->name('servers.index');
                Route::get('servers/{server}', [ServerController::class, 'show'])
                    ->middleware('api.permission:server.read')
                    ->name('servers.show');
                Route::get('servers/{server}/websocket', [ServerController::class, 'websocket'])
                    ->middleware('api.permission:control.console')
                    ->name('servers.websocket');
                Route::post('servers/{server}/power', [ServerController::class, 'power'])
                    ->middleware('api.permission:control.start,control.stop,control.restart,control.kill,control.reinstall')
                    ->name('servers.power');

                // Files
                Route::get('servers/{server}/files/list', [ServerFileController::class, 'index'])
                    ->middleware('api.permission:file.read')
                    ->name('servers.files.list');
                Route::get('servers/{server}/files/contents', [ServerFileController::class, 'contents'])
                    ->middleware('api.permission:file.read')
                    ->name('servers.files.contents');
                Route::put('servers/{server}/files/contents', [ServerFileController::class, 'updateContents'])
                    ->middleware('api.permission:file.update')
                    ->name('servers.files.contents.update');
                Route::post('servers/{server}/files/create-file', [ServerFileController::class, 'storeFile'])
                    ->middleware('api.permission:file.create')
                    ->name('servers.files.store');
                Route::post('servers/{server}/files/create-folder', [ServerFileController::class, 'storeDirectory'])
                    ->middleware('api.permission:file.create')
                    ->name('servers.files.directories.store');
                Route::delete('servers/{server}/files/delete', [ServerFileController::class, 'destroy'])
                    ->middleware('api.permission:file.delete')
                    ->name('servers.files.destroy');
                Route::patch('servers/{server}/files/rename', [ServerFileController::class, 'rename'])
                    ->middleware('api.permission:file.update')
                    ->name('servers.files.rename');
                Route::post('servers/{server}/files/move', [ServerFileController::class, 'move'])
                    ->middleware('api.permission:file.update')
                    ->name('servers.files.move');
                Route::post('servers/{server}/files/copy', [ServerFileController::class, 'copy'])
                    ->middleware('api.permission:file.create')
                    ->name('servers.files.copy');
                Route::patch('servers/{server}/files/permissions', [ServerFileController::class, 'updatePermissions'])
                    ->middleware('api.permission:file.update')
                    ->name('servers.files.permissions.update');
                Route::post('servers/{server}/files/archive', [ServerFileController::class, 'archive'])
                    ->middleware('api.permission:file.create')
                    ->name('servers.files.archive');
                Route::post('servers/{server}/files/extract', [ServerFileController::class, 'extract'])
                    ->middleware('api.permission:file.create')
                    ->name('servers.files.extract');
                Route::post('servers/{server}/files/upload', [ServerFileController::class, 'upload'])
                    ->middleware('api.permission:file.create')
                    ->name('servers.files.upload');

                // Backups
                Route::get('servers/{server}/backups', [ServerBackupController::class, 'index'])
                    ->middleware('api.permission:backup.read')
                    ->name('servers.backups.index');
                Route::post('servers/{server}/backups', [ServerBackupController::class, 'store'])
                    ->middleware('api.permission:backup.create')
                    ->name('servers.backups.store');
                Route::get('servers/{server}/backups/{backup}', [ServerBackupController::class, 'show'])
                    ->middleware('api.permission:backup.read')
                    ->name('servers.backups.show');
                Route::get('servers/{server}/backups/{backup}/download', [ServerBackupController::class, 'download'])
                    ->middleware('api.permission:backup.download')
                    ->name('servers.backups.download');
                Route::post('servers/{server}/backups/{backup}/restore', [ServerBackupController::class, 'restore'])
                    ->middleware('api.permission:backup.restore')
                    ->name('servers.backups.restore');
                Route::delete('servers/{server}/backups/{backup}', [ServerBackupController::class, 'destroy'])
                    ->middleware('api.permission:backup.delete')
                    ->name('servers.backups.destroy');

                // Databases
                Route::get('servers/{server}/databases', [ServerDatabaseController::class, 'index'])
                    ->middleware('api.permission:database.read')
                    ->name('servers.databases.index');
                Route::get('servers/{server}/databases/hosts', [ServerDatabaseController::class, 'hosts'])
                    ->middleware('api.permission:database.read')
                    ->name('servers.databases.hosts');
                Route::post('servers/{server}/databases', [ServerDatabaseController::class, 'store'])
                    ->middleware('api.permission:database.create')
                    ->name('servers.databases.store');
                Route::post('servers/{server}/databases/{database}/rotate-password', [ServerDatabaseController::class, 'rotatePassword'])
                    ->middleware('api.permission:database.update')
                    ->name('servers.databases.rotate-password');
                Route::delete('servers/{server}/databases/{database}', [ServerDatabaseController::class, 'destroy'])
                    ->middleware('api.permission:database.delete')
                    ->name('servers.databases.destroy');

                // Networking: Allocations
                Route::get('servers/{server}/networking/allocations', [ServerAllocationController::class, 'index'])
                    ->middleware('api.permission:allocation.read')
                    ->name('servers.allocations.index');
                Route::post('servers/{server}/networking/allocations', [ServerAllocationController::class, 'store'])
                    ->middleware('api.permission:allocation.create')
                    ->name('servers.allocations.store');
                Route::patch('servers/{server}/networking/allocations/primary', [ServerAllocationController::class, 'updatePrimary'])
                    ->middleware('api.permission:allocation.update')
                    ->name('servers.allocations.primary.update');
                Route::delete('servers/{server}/networking/allocations/{allocation}', [ServerAllocationController::class, 'destroy'])
                    ->middleware('api.permission:allocation.delete')
                    ->name('servers.allocations.destroy');

                // Networking: Firewall
                Route::get('servers/{server}/networking/firewall', [ServerFirewallController::class, 'index'])
                    ->middleware('api.permission:firewall.read')
                    ->name('servers.firewall.index');
                Route::post('servers/{server}/networking/firewall', [ServerFirewallController::class, 'store'])
                    ->middleware('api.permission:firewall.create')
                    ->name('servers.firewall.store');
                Route::delete('servers/{server}/networking/firewall/{rule}', [ServerFirewallController::class, 'destroy'])
                    ->middleware('api.permission:firewall.delete')
                    ->name('servers.firewall.destroy');

                // Networking: Interconnects
                Route::get('servers/{server}/networking/interconnect', [ServerInterconnectController::class, 'index'])
                    ->middleware('api.permission:interconnect.read,settings.read')
                    ->name('servers.interconnect.index');
                Route::post('servers/{server}/networking/interconnect', [ServerInterconnectController::class, 'store'])
                    ->middleware('api.permission:interconnect.create')
                    ->name('servers.interconnect.store');
                Route::post('servers/{server}/networking/interconnect/{interconnect}/join', [ServerInterconnectController::class, 'join'])
                    ->middleware('api.permission:interconnect.update')
                    ->name('servers.interconnect.join');
                Route::post('servers/{server}/networking/interconnect/{interconnect}/leave', [ServerInterconnectController::class, 'leave'])
                    ->middleware('api.permission:interconnect.update')
                    ->name('servers.interconnect.leave');
                Route::post('servers/{server}/networking/interconnect/{interconnect}/add-server', [ServerInterconnectController::class, 'addServer'])
                    ->middleware('api.permission:interconnect.update')
                    ->name('servers.interconnect.add-server');
                Route::post('servers/{server}/networking/interconnect/{interconnect}/remove-server', [ServerInterconnectController::class, 'removeServer'])
                    ->middleware('api.permission:interconnect.update')
                    ->name('servers.interconnect.remove-server');
                Route::delete('servers/{server}/networking/interconnect/{interconnect}', [ServerInterconnectController::class, 'destroy'])
                    ->middleware('api.permission:interconnect.delete')
                    ->name('servers.interconnect.destroy');

                // Workflows
                Route::get('servers/{server}/workflows', [ServerWorkflowController::class, 'index'])
                    ->middleware('api.permission:workflow.read')
                    ->name('servers.workflows.index');
                Route::post('servers/{server}/workflows', [ServerWorkflowController::class, 'store'])
                    ->middleware('api.permission:workflow.create')
                    ->name('servers.workflows.store');
                Route::get('servers/{server}/workflows/{workflow}', [ServerWorkflowController::class, 'show'])
                    ->middleware('api.permission:workflow.read')
                    ->name('servers.workflows.show');
                Route::patch('servers/{server}/workflows/{workflow}', [ServerWorkflowController::class, 'update'])
                    ->middleware('api.permission:workflow.update')
                    ->name('servers.workflows.update');
                Route::delete('servers/{server}/workflows/{workflow}', [ServerWorkflowController::class, 'destroy'])
                    ->middleware('api.permission:workflow.delete')
                    ->name('servers.workflows.destroy');

                // Subusers
                Route::get('servers/{server}/users', [ServerUserController::class, 'index'])
                    ->middleware('api.permission:user.read')
                    ->name('servers.users.index');
                Route::post('servers/{server}/users', [ServerUserController::class, 'store'])
                    ->middleware('api.permission:user.create')
                    ->name('servers.users.store');
                Route::patch('servers/{server}/users/{serverUser}', [ServerUserController::class, 'update'])
                    ->middleware('api.permission:user.update')
                    ->name('servers.users.update');
                Route::delete('servers/{server}/users/{serverUser}', [ServerUserController::class, 'destroy'])
                    ->middleware('api.permission:user.delete')
                    ->name('servers.users.destroy');

                // Server Settings
                Route::get('servers/{server}/settings', [ServerSettingController::class, 'show'])
                    ->middleware('api.permission:settings.read')
                    ->name('servers.settings.show');
                Route::patch('servers/{server}/settings/general', [ServerSettingController::class, 'updateGeneral'])
                    ->middleware('api.permission:settings.rename')
                    ->name('servers.settings.general.update');
                Route::patch('servers/{server}/settings/startup', [ServerSettingController::class, 'updateStartup'])
                    ->middleware('api.permission:settings.startup')
                    ->name('servers.settings.startup.update');
            });

        /*
        |----------------------------------------------------------------------
        | Application API (/api/v1/application/*)
        |----------------------------------------------------------------------
        */
        Route::prefix('application')
            ->name('application.')
            ->middleware(['api.auth:application', 'throttle:api-v1', RecordUserActivity::class])
            ->group(function (): void {
                Route::get('overview', [AppOverviewController::class, 'show'])
                    ->middleware('api.permission:admin.overview.read')
                    ->name('overview');
                Route::get('permissions', [AppOverviewController::class, 'permissions'])
                    ->name('permissions.index');

                // Users
                Route::get('users', [AppUserController::class, 'index'])
                    ->middleware('api.permission:admin.users.read')
                    ->name('users.index');
                Route::post('users', [AppUserController::class, 'store'])
                    ->middleware('api.permission:admin.users.create')
                    ->name('users.store');
                Route::delete('users/bulk', [AppUserController::class, 'bulkDestroy'])
                    ->middleware('api.permission:admin.users.delete')
                    ->name('users.bulk-destroy');
                Route::get('users/{user}', [AppUserController::class, 'show'])
                    ->middleware('api.permission:admin.users.read')
                    ->name('users.show');
                Route::patch('users/{user}', [AppUserController::class, 'update'])
                    ->middleware('api.permission:admin.users.update')
                    ->name('users.update');
                Route::post('users/{user}/suspend', [AppUserController::class, 'suspend'])
                    ->middleware('api.permission:admin.users.suspend')
                    ->name('users.suspend');
                Route::post('users/{user}/unsuspend', [AppUserController::class, 'unsuspend'])
                    ->middleware('api.permission:admin.users.suspend')
                    ->name('users.unsuspend');
                Route::delete('users/{user}', [AppUserController::class, 'destroy'])
                    ->middleware('api.permission:admin.users.delete')
                    ->name('users.destroy');

                // Locations
                Route::get('locations', [AppLocationController::class, 'index'])
                    ->middleware('api.permission:admin.locations.read')
                    ->name('locations.index');
                Route::post('locations', [AppLocationController::class, 'store'])
                    ->middleware('api.permission:admin.locations.create')
                    ->name('locations.store');
                Route::delete('locations/bulk', [AppLocationController::class, 'bulkDestroy'])
                    ->middleware('api.permission:admin.locations.delete')
                    ->name('locations.bulk-destroy');
                Route::get('locations/{location}', [AppLocationController::class, 'show'])
                    ->middleware('api.permission:admin.locations.read')
                    ->name('locations.show');
                Route::patch('locations/{location}', [AppLocationController::class, 'update'])
                    ->middleware('api.permission:admin.locations.update')
                    ->name('locations.update');
                Route::delete('locations/{location}', [AppLocationController::class, 'destroy'])
                    ->middleware('api.permission:admin.locations.delete')
                    ->name('locations.destroy');

                // Nodes & Allocations
                Route::get('nodes', [AppNodeController::class, 'index'])
                    ->middleware('api.permission:admin.nodes.read')
                    ->name('nodes.index');
                Route::post('nodes', [AppNodeController::class, 'store'])
                    ->middleware('api.permission:admin.nodes.create')
                    ->name('nodes.store');
                Route::delete('nodes/bulk', [AppNodeController::class, 'bulkDestroy'])
                    ->middleware('api.permission:admin.nodes.delete')
                    ->name('nodes.bulk-destroy');
                Route::get('nodes/{node}', [AppNodeController::class, 'show'])
                    ->middleware('api.permission:admin.nodes.read')
                    ->name('nodes.show');
                Route::patch('nodes/{node}', [AppNodeController::class, 'update'])
                    ->middleware('api.permission:admin.nodes.update')
                    ->name('nodes.update');
                Route::delete('nodes/{node}', [AppNodeController::class, 'destroy'])
                    ->middleware('api.permission:admin.nodes.delete')
                    ->name('nodes.destroy');
                Route::post('nodes/{node}/configuration-token', [AppNodeController::class, 'configurationToken'])
                    ->middleware('api.permission:admin.nodes.configure')
                    ->name('nodes.configure-token');

                Route::get('nodes/{node}/allocations', [AppNodeAllocationController::class, 'index'])
                    ->middleware('api.permission:admin.allocations.read')
                    ->name('nodes.allocations.index');
                Route::post('nodes/{node}/allocations', [AppNodeAllocationController::class, 'store'])
                    ->middleware('api.permission:admin.allocations.create')
                    ->name('nodes.allocations.store');
                Route::delete('nodes/{node}/allocations/bulk', [AppNodeAllocationController::class, 'bulkDestroy'])
                    ->middleware('api.permission:admin.allocations.delete')
                    ->name('nodes.allocations.bulk-destroy');
                Route::delete('nodes/{node}/allocations/{allocation}', [AppNodeAllocationController::class, 'destroy'])
                    ->middleware('api.permission:admin.allocations.delete')
                    ->name('nodes.allocations.destroy');

                // Cargo & Depot
                Route::get('cargo', [AppCargoController::class, 'index'])
                    ->middleware('api.permission:admin.cargo.read')
                    ->name('cargo.index');
                Route::post('cargo', [AppCargoController::class, 'store'])
                    ->middleware('api.permission:admin.cargo.create')
                    ->name('cargo.store');
                Route::post('cargo/import', [AppCargoController::class, 'import'])
                    ->middleware('api.permission:admin.cargo.import')
                    ->name('cargo.import');
                Route::delete('cargo/bulk', [AppCargoController::class, 'bulkDestroy'])
                    ->middleware('api.permission:admin.cargo.delete')
                    ->name('cargo.bulk-destroy');
                Route::get('cargo/{cargo}', [AppCargoController::class, 'show'])
                    ->middleware('api.permission:admin.cargo.read')
                    ->name('cargo.show');
                Route::patch('cargo/{cargo}', [AppCargoController::class, 'update'])
                    ->middleware('api.permission:admin.cargo.update')
                    ->name('cargo.update');
                Route::delete('cargo/{cargo}', [AppCargoController::class, 'destroy'])
                    ->middleware('api.permission:admin.cargo.delete')
                    ->name('cargo.destroy');

                Route::get('depot', [AppDepotController::class, 'index'])
                    ->middleware('api.permission:admin.depot.read')
                    ->name('depot.index');
                Route::post('depot/{key}/install', [AppDepotController::class, 'install'])
                    ->middleware('api.permission:admin.depot.install')
                    ->name('depot.install');
                Route::delete('depot/{key}', [AppDepotController::class, 'destroy'])
                    ->middleware('api.permission:admin.depot.delete')
                    ->name('depot.destroy');

                // Servers
                Route::get('servers', [AppServerController::class, 'index'])
                    ->middleware('api.permission:admin.servers.read')
                    ->name('servers.index');
                Route::post('servers', [AppServerController::class, 'store'])
                    ->middleware('api.permission:admin.servers.create')
                    ->name('servers.store');
                Route::delete('servers/bulk', [AppServerController::class, 'bulkDestroy'])
                    ->middleware('api.permission:admin.servers.delete')
                    ->name('servers.bulk-destroy');
                Route::get('servers/{server}', [AppServerController::class, 'show'])
                    ->middleware('api.permission:admin.servers.read')
                    ->name('servers.show');
                Route::patch('servers/{server}', [AppServerController::class, 'update'])
                    ->middleware('api.permission:admin.servers.update')
                    ->name('servers.update');
                Route::patch('servers/{server}/startup', [AppServerController::class, 'updateStartup'])
                    ->middleware('api.permission:admin.servers.startup')
                    ->name('servers.update-startup');
                Route::get('servers/{server}/allocations', [AppServerAllocationController::class, 'index'])
                    ->middleware('api.permission:admin.servers.read')
                    ->name('servers.allocations.index');
                Route::post('servers/{server}/allocations', [AppServerAllocationController::class, 'store'])
                    ->middleware('api.permission:admin.servers.update')
                    ->name('servers.allocations.store');
                Route::patch('servers/{server}/allocations/primary', [AppServerAllocationController::class, 'updatePrimary'])
                    ->middleware('api.permission:admin.servers.update')
                    ->name('servers.allocations.primary.update');
                Route::delete('servers/{server}/allocations/{allocation}', [AppServerAllocationController::class, 'destroy'])
                    ->middleware('api.permission:admin.servers.update')
                    ->name('servers.allocations.destroy');
                Route::post('servers/{server}/reinstall', [AppServerController::class, 'reinstall'])
                    ->middleware('api.permission:admin.servers.reinstall')
                    ->name('servers.reinstall');
                Route::get('servers/{server}/install-log', [AppServerController::class, 'installLog'])
                    ->middleware('api.permission:admin.servers.install_log')
                    ->name('servers.install-log');
                Route::post('servers/{server}/transfer', [AppServerController::class, 'transfer'])
                    ->middleware('api.permission:admin.servers.transfer')
                    ->name('servers.transfer');
                Route::post('servers/{server}/transfer/cancel', [AppServerController::class, 'cancelTransfer'])
                    ->middleware('api.permission:admin.servers.transfer')
                    ->name('servers.transfer.cancel');
                Route::delete('servers/{server}', [AppServerController::class, 'destroy'])
                    ->middleware('api.permission:admin.servers.delete')
                    ->name('servers.destroy');

                // Database Hosts
                Route::get('database-hosts', [AppDatabaseHostController::class, 'index'])
                    ->middleware('api.permission:admin.database_hosts.read')
                    ->name('database-hosts.index');
                Route::post('database-hosts', [AppDatabaseHostController::class, 'store'])
                    ->middleware('api.permission:admin.database_hosts.create')
                    ->name('database-hosts.store');
                Route::delete('database-hosts/bulk', [AppDatabaseHostController::class, 'bulkDestroy'])
                    ->middleware('api.permission:admin.database_hosts.delete')
                    ->name('database-hosts.bulk-destroy');
                Route::get('database-hosts/{databaseHost}', [AppDatabaseHostController::class, 'show'])
                    ->middleware('api.permission:admin.database_hosts.read')
                    ->name('database-hosts.show');
                Route::patch('database-hosts/{databaseHost}', [AppDatabaseHostController::class, 'update'])
                    ->middleware('api.permission:admin.database_hosts.update')
                    ->name('database-hosts.update');
                Route::post('database-hosts/{databaseHost}/test', [AppDatabaseHostController::class, 'testConnection'])
                    ->middleware('api.permission:admin.database_hosts.test')
                    ->name('database-hosts.test');
                Route::delete('database-hosts/{databaseHost}', [AppDatabaseHostController::class, 'destroy'])
                    ->middleware('api.permission:admin.database_hosts.delete')
                    ->name('database-hosts.destroy');

                // Activity & Settings
                Route::get('activity', [AppActivityController::class, 'index'])
                    ->middleware('api.permission:admin.activity.read')
                    ->name('activity.index');

                Route::get('settings', [AppSettingController::class, 'show'])
                    ->middleware('api.permission:admin.settings.read')
                    ->name('settings.show');
                Route::patch('settings', [AppSettingController::class, 'update'])
                    ->middleware('api.permission:admin.settings.update')
                    ->name('settings.update');

                // API Keys Administration
                Route::get('api-keys', [AppApiKeyController::class, 'index'])
                    ->middleware('api.permission:admin.api_keys.read')
                    ->name('api-keys.index');
                Route::post('api-keys', [AppApiKeyController::class, 'store'])
                    ->middleware('api.permission:admin.api_keys.create')
                    ->name('api-keys.store');
                Route::delete('api-keys/bulk', [AppApiKeyController::class, 'bulkDestroy'])
                    ->middleware('api.permission:admin.api_keys.delete')
                    ->name('api-keys.bulk-destroy');
                Route::get('api-keys/{apiKey}', [AppApiKeyController::class, 'show'])
                    ->middleware('api.permission:admin.api_keys.read')
                    ->name('api-keys.show');
                Route::patch('api-keys/{apiKey}', [AppApiKeyController::class, 'update'])
                    ->middleware('api.permission:admin.api_keys.update')
                    ->name('api-keys.update');
                Route::delete('api-keys/{apiKey}', [AppApiKeyController::class, 'destroy'])
                    ->middleware('api.permission:admin.api_keys.delete')
                    ->name('api-keys.destroy');
            });
    });
