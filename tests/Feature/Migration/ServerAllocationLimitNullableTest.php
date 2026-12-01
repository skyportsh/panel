<?php

declare(strict_types=1);

use Illuminate\Database\Schema\Blueprint;
use Illuminate\Foundation\Testing\RefreshDatabase;
use Illuminate\Support\Facades\Schema;

uses(RefreshDatabase::class);

function serverAllocationLimitColumn(): array
{
    return collect(Schema::getColumns('servers'))->firstWhere('name', 'allocation_limit');
}

it('makes allocation_limit nullable on installs that shipped it as NOT NULL DEFAULT 0', function () {
    Schema::table('servers', function (Blueprint $table) {
        $table->unsignedInteger('allocation_limit')->nullable(false)->default(0)->change();
    });

    expect(serverAllocationLimitColumn()['nullable'])->toBeFalse();

    $migration = require database_path('migrations/2026_12_01_000000_make_server_allocation_limit_nullable.php');
    $migration->up();

    $column = serverAllocationLimitColumn();

    expect($column['nullable'])->toBeTrue()
        ->and($column['default'])->toBeIn([null, 'NULL']);
});

it('keeps the shipped add_missing_server_columns migration unchanged', function () {
    $contents = file_get_contents(database_path('migrations/2026_04_12_190000_add_missing_server_columns.php'));

    expect($contents)->toContain("\$table->unsignedInteger('allocation_limit')->default(0)->after('backup_limit');");
});
