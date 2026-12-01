<?php

use App\Http\Controllers\ApiDocsController;
use App\Http\Controllers\Auth\PasskeyAuthenticationController;
use App\Http\Controllers\Client\ServerAllocationsController;
use App\Http\Controllers\Client\ServerBackupsController;
use App\Http\Controllers\Client\ServerConsoleController;
use App\Http\Controllers\Client\ServerDatabasesController;
use App\Http\Controllers\Client\ServerFilesController;
use App\Http\Controllers\Client\ServerFirewallController;
use App\Http\Controllers\Client\ServerInterconnectController;
use App\Http\Controllers\Client\ServerPowerController;
use App\Http\Controllers\Client\ServerSettingsController;
use App\Http\Controllers\Client\ServerTransferStatusController;
use App\Http\Controllers\Client\ServerUsersController;
use App\Http\Controllers\Client\ServerWebsocketController;
use App\Http\Controllers\Client\ServerWorkflowsController;
use App\Http\Controllers\HomeController;
use Illuminate\Support\Facades\Auth;
use Illuminate\Support\Facades\Route;

Route::get('/', function () {
    if (Auth::check()) {
        return to_route('home');
    }

    return to_route('login');
});

Route::get('docs/api', [ApiDocsController::class, 'show'])
    ->middleware('throttle:api-docs')
    ->name('docs.api');

Route::middleware('guest')->group(function () {
    Route::get('login/passkeys/options', [
        PasskeyAuthenticationController::class,
        'create',
    ])->name('passkeys.authentication.create');
    Route::post('login/passkeys', [
        PasskeyAuthenticationController::class,
        'store',
    ])
        ->middleware('throttle:passkeys.login')
        ->name('passkeys.authentication.store');
});

Route::middleware(['auth', 'throttle:client-mutations'])->group(function () {
    Route::get('home', [HomeController::class, 'index'])->name('home');
    Route::get('server/{server}/console', [
        ServerConsoleController::class,
        'show',
    ])->name('client.servers.console');
    Route::get('server/{server}/files', [
        ServerFilesController::class,
        'show',
    ])->name('client.servers.files');
    Route::get('server/{server}/settings', [
        ServerSettingsController::class,
        'show',
    ])->name('client.servers.settings');
    Route::patch('server/{server}/settings/general', [
        ServerSettingsController::class,
        'updateGeneral',
    ])->name('client.servers.settings.general.update');
    Route::patch('server/{server}/settings/startup', [
        ServerSettingsController::class,
        'updateStartup',
    ])->name('client.servers.settings.startup.update');
    Route::get('server/{server}/networking/allocations', [
        ServerAllocationsController::class,
        'index',
    ])->name('client.servers.allocations');
    Route::post('server/{server}/networking/allocations', [
        ServerAllocationsController::class,
        'store',
    ])
        ->middleware('throttle:client-allocations')
        ->name('client.servers.allocations.store');
    Route::patch('server/{server}/networking/allocations/primary', [
        ServerAllocationsController::class,
        'updatePrimary',
    ])->name('client.servers.allocations.primary.update');
    Route::delete('server/{server}/networking/allocations/{allocation}', [
        ServerAllocationsController::class,
        'destroy',
    ])
        ->middleware('throttle:client-allocations')
        ->name('client.servers.allocations.destroy');
    Route::get('server/{server}/networking/firewall', [
        ServerFirewallController::class,
        'index',
    ])->name('client.servers.firewall');
    Route::post('server/{server}/networking/firewall', [
        ServerFirewallController::class,
        'store',
    ])->name('client.servers.firewall.store');
    Route::delete('server/{server}/networking/firewall/{rule}', [
        ServerFirewallController::class,
        'destroy',
    ])->name('client.servers.firewall.destroy');
    Route::get('server/{server}/workflows', [
        ServerWorkflowsController::class,
        'index',
    ])->name('client.servers.workflows');
    Route::post('server/{server}/workflows', [
        ServerWorkflowsController::class,
        'store',
    ])->name('client.servers.workflows.store');
    Route::patch('server/{server}/workflows/{workflow}', [
        ServerWorkflowsController::class,
        'update',
    ])->name('client.servers.workflows.update');
    Route::delete('server/{server}/workflows/{workflow}', [
        ServerWorkflowsController::class,
        'destroy',
    ])->name('client.servers.workflows.destroy');
    Route::get('server/{server}/backups', [
        ServerBackupsController::class,
        'index',
    ])->name('client.servers.backups');
    Route::post('server/{server}/backups', [
        ServerBackupsController::class,
        'store',
    ])->name('client.servers.backups.store');
    Route::post('server/{server}/backups/{backup}/restore', [
        ServerBackupsController::class,
        'restore',
    ])->name('client.servers.backups.restore');
    Route::get('server/{server}/backups/{backup}/download', [
        ServerBackupsController::class,
        'download',
    ])->name('client.servers.backups.download');
    Route::delete('server/{server}/backups/{backup}', [
        ServerBackupsController::class,
        'destroy',
    ])->name('client.servers.backups.destroy');
    Route::get('server/{server}/databases', [
        ServerDatabasesController::class,
        'index',
    ])->name('client.servers.databases');
    Route::post('server/{server}/databases', [
        ServerDatabasesController::class,
        'store',
    ])
        ->middleware('throttle:client-databases')
        ->name('client.servers.databases.store');
    Route::post('server/{server}/databases/{database}/rotate-password', [
        ServerDatabasesController::class,
        'rotatePassword',
    ])->name('client.servers.databases.rotate-password');
    Route::delete('server/{server}/databases/{database}', [
        ServerDatabasesController::class,
        'destroy',
    ])
        ->middleware('throttle:client-databases')
        ->name('client.servers.databases.destroy');
    Route::get('server/{server}/users', [
        ServerUsersController::class,
        'index',
    ])->name('client.servers.users');
    Route::post('server/{server}/users', [
        ServerUsersController::class,
        'store',
    ])->name('client.servers.users.store');
    Route::patch('server/{server}/users/{serverUser}', [
        ServerUsersController::class,
        'update',
    ])->name('client.servers.users.update');
    Route::delete('server/{server}/users/{serverUser}', [
        ServerUsersController::class,
        'destroy',
    ])->name('client.servers.users.destroy');
    Route::get('server/{server}/networking/interconnect', [
        ServerInterconnectController::class,
        'index',
    ])->name('client.servers.interconnect');
    Route::post('server/{server}/networking/interconnect', [
        ServerInterconnectController::class,
        'store',
    ])->name('client.servers.interconnect.store');
    Route::post('server/{server}/networking/interconnect/{interconnect}/join', [
        ServerInterconnectController::class,
        'join',
    ])->name('client.servers.interconnect.join');
    Route::post('server/{server}/networking/interconnect/{interconnect}/leave', [
        ServerInterconnectController::class,
        'leave',
    ])->name('client.servers.interconnect.leave');
    Route::post('server/{server}/networking/interconnect/{interconnect}/add-server', [
        ServerInterconnectController::class,
        'addServer',
    ])->name('client.servers.interconnect.add-server');
    Route::post('server/{server}/networking/interconnect/{interconnect}/remove-server', [
        ServerInterconnectController::class,
        'removeServer',
    ])->name('client.servers.interconnect.remove-server');
    Route::delete('server/{server}/networking/interconnect/{interconnect}', [
        ServerInterconnectController::class,
        'destroy',
    ])->name('client.servers.interconnect.destroy');
    Route::get('api/client/servers/{server}/files/contents', [
        ServerFilesController::class,
        'contents',
    ])->name('client.servers.files.contents');
    Route::put('api/client/servers/{server}/files/contents', [
        ServerFilesController::class,
        'updateContents',
    ])->name('client.servers.files.contents.update');
    Route::post('api/client/servers/{server}/files', [
        ServerFilesController::class,
        'storeFile',
    ])->name('client.servers.files.store');
    Route::post('api/client/servers/{server}/files/directories', [
        ServerFilesController::class,
        'storeDirectory',
    ])->name('client.servers.files.directories.store');
    Route::delete('api/client/servers/{server}/files', [
        ServerFilesController::class,
        'destroy',
    ])->name('client.servers.files.destroy');
    Route::patch('api/client/servers/{server}/files/rename', [
        ServerFilesController::class,
        'rename',
    ])->name('client.servers.files.rename');
    Route::post('api/client/servers/{server}/files/move', [
        ServerFilesController::class,
        'move',
    ])->name('client.servers.files.move');
    Route::post('api/client/servers/{server}/files/copy', [
        ServerFilesController::class,
        'copy',
    ])->name('client.servers.files.copy');
    Route::patch('api/client/servers/{server}/files/permissions', [
        ServerFilesController::class,
        'updatePermissions',
    ])->name('client.servers.files.permissions.update');
    Route::post('api/client/servers/{server}/files/archive', [
        ServerFilesController::class,
        'archive',
    ])
        ->middleware('throttle:client-archives')
        ->name('client.servers.files.archive');
    Route::post('api/client/servers/{server}/files/extract', [
        ServerFilesController::class,
        'extract',
    ])
        ->middleware('throttle:client-archives')
        ->name('client.servers.files.extract');
    Route::post('api/client/servers/{server}/files/upload', [
        ServerFilesController::class,
        'upload',
    ])
        ->middleware('throttle:client-uploads')
        ->name('client.servers.files.upload');
    Route::post('api/client/servers/{server}/power', [
        ServerPowerController::class,
        'store',
    ])
        ->middleware('throttle:client-power')
        ->name('client.servers.power');
    Route::get('api/client/servers/{server}/websocket', [
        ServerWebsocketController::class,
        'show',
    ])->name('client.servers.websocket');
    Route::get('api/client/servers/{server}/transfer', ServerTransferStatusController::class)
        ->name('client.servers.transfer');
});

require __DIR__.'/settings.php';
require __DIR__.'/admin.php';
