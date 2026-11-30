<?php

declare(strict_types=1);

use Illuminate\Foundation\Testing\RefreshDatabase;
use Illuminate\Support\Facades\Schema;

uses(RefreshDatabase::class);

/*
 * SQLite does not enforce VARCHAR lengths, so a too-short column only fails in
 * production on MySQL ("Data too long for column"). Assert the column types
 * directly so they stay in line with UpdateServerStartupRequest validation.
 */
it('stores startup command overrides as text', function () {
    expect(Schema::getColumnType('servers', 'startup_command_override'))->toBe('text');
});
