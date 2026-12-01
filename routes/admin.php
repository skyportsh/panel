<?php

use App\Http\Controllers\Admin\ApiKeysController;
use App\Http\Controllers\Admin\AuditLogController;
use App\Http\Controllers\Admin\CargoController;
use App\Http\Controllers\Admin\DashboardController;
use App\Http\Controllers\Admin\DatabaseHostsController;
use App\Http\Controllers\Admin\DepotController;
use App\Http\Controllers\Admin\LocationsController;
use App\Http\Controllers\Admin\NodesController;
use App\Http\Controllers\Admin\ServersController;
use App\Http\Controllers\Admin\SettingsController;
use App\Http\Controllers\Admin\UsersController;
use App\Http\Middleware\EnsureUserIsAdmin;
use Illuminate\Support\Facades\Route;

Route::middleware(['auth', EnsureUserIsAdmin::class])
    ->prefix('admin')
    ->name('admin.')
    ->group(function () {
        Route::get('/', [DashboardController::class, 'index'])->name(
            'dashboard',
        );

        Route::get('users', [UsersController::class, 'index'])->name(
            'users.index',
        );
        Route::post('users', [UsersController::class, 'store'])->name(
            'users.store',
        );
        Route::patch('users/{user}', [UsersController::class, 'update'])->name(
            'users.update',
        );
        Route::post('users/{user}/suspend', [
            UsersController::class,
            'suspend',
        ])->name('users.suspend');
        Route::post('users/{user}/unsuspend', [
            UsersController::class,
            'unsuspend',
        ])->name('users.unsuspend');
        Route::post('users/{user}/impersonate', [
            UsersController::class,
            'impersonate',
        ])->name('users.impersonate');
        Route::delete('users/bulk-destroy', [
            UsersController::class,
            'bulkDestroy',
        ])->name('users.bulk-destroy');
        Route::delete('users/{user}', [
            UsersController::class,
            'destroy',
        ])->name('users.destroy');

        Route::get('cargo', [CargoController::class, 'index'])->name(
            'cargo.index',
        );
        Route::post('cargo', [CargoController::class, 'store'])->name(
            'cargo.store',
        );
        Route::post('cargo/import', [
            CargoController::class,
            'importCargo',
        ])->name('cargo.import');
        Route::patch('cargo/{cargo}', [CargoController::class, 'update'])->name(
            'cargo.update',
        );
        Route::delete('cargo/bulk-destroy', [
            CargoController::class,
            'bulkDestroy',
        ])->name('cargo.bulk-destroy');
        Route::delete('cargo/{cargo}', [
            CargoController::class,
            'destroy',
        ])->name('cargo.destroy');

        Route::post('depot/{key}/install', [
            DepotController::class,
            'install',
        ])->name('depot.install');
        Route::delete('depot/{key}', [
            DepotController::class,
            'destroy',
        ])->name('depot.destroy');

        Route::get('locations', [LocationsController::class, 'index'])->name(
            'locations.index',
        );
        Route::post('locations', [LocationsController::class, 'store'])->name(
            'locations.store',
        );
        Route::patch('locations/{location}', [
            LocationsController::class,
            'update',
        ])->name('locations.update');
        Route::delete('locations/bulk-destroy', [
            LocationsController::class,
            'bulkDestroy',
        ])->name('locations.bulk-destroy');
        Route::delete('locations/{location}', [
            LocationsController::class,
            'destroy',
        ])->name('locations.destroy');

        Route::get('nodes', [NodesController::class, 'index'])->name(
            'nodes.index',
        );
        Route::post('nodes', [NodesController::class, 'store'])->name(
            'nodes.store',
        );
        Route::post('nodes/{node}/configure-token', [
            NodesController::class,
            'generateConfigurationToken',
        ])->name('nodes.configure-token');
        Route::post('nodes/{node}/allocations', [
            NodesController::class,
            'storeAllocation',
        ])->name('nodes.allocations.store');
        Route::delete('nodes/{node}/allocations/bulk-destroy', [
            NodesController::class,
            'bulkDestroyAllocations',
        ])->name('nodes.allocations.bulk-destroy');
        Route::delete('nodes/{node}/allocations/{allocation}', [
            NodesController::class,
            'destroyAllocation',
        ])->name('nodes.allocations.destroy');
        Route::patch('nodes/{node}', [NodesController::class, 'update'])->name(
            'nodes.update',
        );
        Route::delete('nodes/bulk-destroy', [
            NodesController::class,
            'bulkDestroy',
        ])->name('nodes.bulk-destroy');
        Route::delete('nodes/{node}', [
            NodesController::class,
            'destroy',
        ])->name('nodes.destroy');

        Route::get('servers', [ServersController::class, 'index'])->name(
            'servers.index',
        );
        Route::get('servers/{server}/install-log', [
            ServersController::class,
            'downloadInstallLog',
        ])->name('servers.install-log');
        Route::post('servers/{server}/reinstall', [
            ServersController::class,
            'reinstall',
        ])->name('servers.reinstall');
        Route::post('servers', [ServersController::class, 'store'])->name(
            'servers.store',
        );
        Route::patch('servers/{server}', [
            ServersController::class,
            'update',
        ])->name('servers.update');
        Route::patch('servers/{server}/startup', [
            ServersController::class,
            'updateStartup',
        ])->name('servers.update-startup');
        Route::post('servers/{server}/allocations', [
            ServersController::class,
            'storeAllocation',
        ])->name('servers.allocations.store');
        Route::patch('servers/{server}/allocations/primary', [
            ServersController::class,
            'updatePrimaryAllocation',
        ])->name('servers.allocations.primary.update');
        Route::delete('servers/{server}/allocations/{allocation}', [
            ServersController::class,
            'destroyAllocation',
        ])->name('servers.allocations.destroy');
        Route::post('servers/{server}/transfer', [
            ServersController::class,
            'transfer',
        ])->name('servers.transfer');
        Route::get('servers/{server}/transfer', [
            ServersController::class,
            'showTransfer',
        ])->name('servers.transfer.show');
        Route::post('servers/{server}/transfer/cancel', [
            ServersController::class,
            'cancelTransfer',
        ])->name('servers.transfer.cancel');
        Route::delete('servers/bulk-destroy', [
            ServersController::class,
            'bulkDestroy',
        ])->name('servers.bulk-destroy');
        Route::delete('servers/{server}', [
            ServersController::class,
            'destroy',
        ])->name('servers.destroy');

        Route::get('databases', [DatabaseHostsController::class, 'index'])->name(
            'databases.index',
        );
        Route::post('databases', [DatabaseHostsController::class, 'store'])->name(
            'databases.store',
        );
        Route::post('databases/{databaseHost}/test', [
            DatabaseHostsController::class,
            'testConnection',
        ])->name('databases.test');
        Route::patch('databases/{databaseHost}', [
            DatabaseHostsController::class,
            'update',
        ])->name('databases.update');
        Route::delete('databases/bulk-destroy', [
            DatabaseHostsController::class,
            'bulkDestroy',
        ])->name('databases.bulk-destroy');
        Route::delete('databases/{databaseHost}', [
            DatabaseHostsController::class,
            'destroy',
        ])->name('databases.destroy');

        Route::get('activity', [AuditLogController::class, 'index'])->name(
            'activity.index',
        );

        Route::get('api-keys', [ApiKeysController::class, 'index'])->name(
            'api-keys.index',
        );
        Route::post('api-keys', [ApiKeysController::class, 'store'])->name(
            'api-keys.store',
        );
        Route::patch('api-keys/{apiKey}', [ApiKeysController::class, 'update'])->name(
            'api-keys.update',
        );
        Route::delete('api-keys/bulk-destroy', [ApiKeysController::class, 'bulkDestroy'])->name(
            'api-keys.bulk-destroy',
        );
        Route::delete('api-keys/{apiKey}', [ApiKeysController::class, 'destroy'])->name(
            'api-keys.destroy',
        );

        Route::get('settings', [SettingsController::class, 'index'])->name(
            'settings.index',
        );
        Route::patch('settings', [SettingsController::class, 'update'])->name(
            'settings.update',
        );
    });

Route::post('admin/stop-impersonating', [
    UsersController::class,
    'stopImpersonating',
])
    ->name('admin.stop-impersonating')
    ->middleware(['auth']);
