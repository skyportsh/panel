<?php

use Illuminate\Database\Migrations\Migration;
use Illuminate\Database\Schema\Blueprint;
use Illuminate\Support\Facades\Schema;

return new class extends Migration
{
    public function up(): void
    {
        Schema::table('nodes', function (Blueprint $table): void {
            if (! Schema::hasColumn('nodes', 'system_info')) {
                $table->json('system_info')->nullable()->after('daemon_version');
            }
        });
    }

    public function down(): void
    {
        Schema::table('nodes', function (Blueprint $table): void {
            if (Schema::hasColumn('nodes', 'system_info')) {
                $table->dropColumn('system_info');
            }
        });
    }
};
