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
            if (! Schema::hasColumn('server_transfers', 'source_cleaned_at')) {
                $table->timestamp('source_cleaned_at')->nullable()->after('target_prepared_at');
            }

            if (! Schema::hasColumn('server_transfers', 'source_cleanup_outcome')) {
                $table->string('source_cleanup_outcome', 16)->nullable()->after('source_cleaned_at');
            }

            if (! Schema::hasColumn('server_transfers', 'source_cleanup_attempts')) {
                $table->unsignedSmallInteger('source_cleanup_attempts')->default(0)->after('source_cleanup_outcome');
            }

            if (! Schema::hasColumn('server_transfers', 'source_cleanup_error')) {
                $table->text('source_cleanup_error')->nullable()->after('source_cleanup_attempts');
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
                ['source_cleaned_at', 'source_cleanup_outcome', 'source_cleanup_attempts', 'source_cleanup_error'],
                static fn (string $column): bool => Schema::hasColumn('server_transfers', $column),
            ));

            if ($columns !== []) {
                $table->dropColumn($columns);
            }
        });
    }
};
