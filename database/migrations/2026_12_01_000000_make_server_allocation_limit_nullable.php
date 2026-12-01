<?php

use Illuminate\Database\Migrations\Migration;
use Illuminate\Database\Schema\Blueprint;
use Illuminate\Support\Facades\Schema;

/**
 * A blank allocation_limit means "inherit the global allocations limit" (NULL),
 * but installs created from 2026_04_12_190000 have NOT NULL DEFAULT 0, so saving
 * a blank limit failed. Existing explicit values (including 0) are preserved.
 */
return new class extends Migration
{
    public function up(): void
    {
        Schema::table('servers', function (Blueprint $table) {
            $table->unsignedInteger('allocation_limit')->nullable()->default(null)->change();
        });
    }

    public function down(): void
    {
        Schema::table('servers', function (Blueprint $table) {
            $table->unsignedInteger('allocation_limit')->nullable(false)->default(0)->change();
        });
    }
};
