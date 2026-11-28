<?php

use Illuminate\Database\Migrations\Migration;
use Illuminate\Database\Schema\Blueprint;
use Illuminate\Support\Facades\DB;
use Illuminate\Support\Facades\Schema;

return new class extends Migration
{
    public function up(): void
    {
        if (! Schema::hasTable('server_users')) {
            return;
        }

        if (! Schema::hasColumn('server_users', 'email')) {
            Schema::table('server_users', function (Blueprint $table) {
                $table->string('email')->nullable()->after('user_id');
            });

            DB::table('server_users')
                ->join('users', 'users.id', '=', 'server_users.user_id')
                ->whereNull('server_users.email')
                ->select(['server_users.id', 'users.email'])
                ->chunkById(100, function ($rows): void {
                    foreach ($rows as $row) {
                        DB::table('server_users')
                            ->where('id', $row->id)
                            ->update(['email' => mb_strtolower(trim((string) $row->email))]);
                    }
                }, 'server_users.id', 'id');

            Schema::table('server_users', function (Blueprint $table) {
                $table->string('email')->nullable(false)->change();
                $table->unique(['server_id', 'email']);
            });
        }

        Schema::table('server_users', function (Blueprint $table) {
            $table->unsignedBigInteger('user_id')->nullable()->change();
        });
    }

    public function down(): void
    {
        if (! Schema::hasTable('server_users')) {
            return;
        }

        DB::table('server_users')->whereNull('user_id')->delete();

        Schema::table('server_users', function (Blueprint $table) {
            $table->unsignedBigInteger('user_id')->nullable(false)->change();

            if (Schema::hasColumn('server_users', 'email')) {
                $table->dropUnique(['server_id', 'email']);
                $table->dropColumn('email');
            }
        });
    }
};
