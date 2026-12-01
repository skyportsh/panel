<?php

use Illuminate\Database\Migrations\Migration;
use Illuminate\Database\Schema\Blueprint;
use Illuminate\Support\Facades\Schema;

return new class extends Migration
{
    /**
     * @var list<string>
     */
    private array $columns = ['bytes_done', 'bytes_total', 'bytes_per_second'];

    public function up(): void
    {
        if (! Schema::hasTable('server_transfers')) {
            return;
        }

        Schema::table('server_transfers', function (Blueprint $table): void {
            $previous = 'progress';

            foreach ($this->columns as $column) {
                if (! Schema::hasColumn('server_transfers', $column)) {
                    $table->unsignedBigInteger($column)->nullable()->after($previous);
                }

                $previous = $column;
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
                $this->columns,
                static fn (string $column): bool => Schema::hasColumn('server_transfers', $column),
            ));

            if ($columns !== []) {
                $table->dropColumn($columns);
            }
        });
    }
};
