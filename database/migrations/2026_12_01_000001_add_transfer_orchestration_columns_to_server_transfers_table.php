<?php

use Illuminate\Database\Migrations\Migration;
use Illuminate\Database\Schema\Blueprint;
use Illuminate\Support\Facades\Schema;

return new class extends Migration
{
    public function up(): void
    {
        if (! Schema::hasTable('server_transfers')) {
            return;
        }

        Schema::table('server_transfers', function (Blueprint $table): void {
            if (! Schema::hasColumn('server_transfers', 'archive_sha256')) {
                $table->string('archive_sha256', 64)->nullable()->after('archive_size_bytes');
            }

            if (! Schema::hasColumn('server_transfers', 'target_prepared_at')) {
                $table->timestamp('target_prepared_at')->nullable()->after('progress');
            }
        });
    }

    public function down(): void
    {
        if (! Schema::hasTable('server_transfers')) {
            return;
        }

        Schema::table('server_transfers', function (Blueprint $table): void {
            $columns = array_values(array_filter(
                ['archive_sha256', 'target_prepared_at'],
                static fn (string $column): bool => Schema::hasColumn('server_transfers', $column),
            ));

            if ($columns !== []) {
                $table->dropColumn($columns);
            }
        });
    }
};
