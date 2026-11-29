<?php

use Illuminate\Database\Migrations\Migration;
use Illuminate\Database\Schema\Blueprint;
use Illuminate\Support\Facades\Schema;

return new class extends Migration
{
    /**
     * Add composite indexes optimized for large multi-node deployments and API pagination.
     */
    public function up(): void
    {
        $this->addIndexIfMissing('servers', ['user_id', 'status'], 'servers_user_status_idx');
        $this->addIndexIfMissing('servers', ['node_id', 'status'], 'servers_node_status_idx');
        $this->addIndexIfMissing('servers', ['updated_at'], 'servers_updated_at_idx');
        $this->addIndexIfMissing('allocations', ['node_id', 'server_id', 'port'], 'allocations_node_server_port_idx');
        $this->addIndexIfMissing('user_activities', ['created_at'], 'user_activities_created_at_idx');
        $this->addIndexIfMissing('user_activities', ['route_name', 'created_at'], 'user_activities_route_created_idx');
        $this->addIndexIfMissing('backups', ['server_id', 'created_at'], 'backups_server_created_idx');
        $this->addIndexIfMissing('server_users', ['user_id', 'server_id'], 'server_users_user_server_idx');
    }

    /**
     * Reverse the migrations.
     */
    public function down(): void
    {
        $this->dropIndexIfExists('servers', 'servers_user_status_idx');
        $this->dropIndexIfExists('servers', 'servers_node_status_idx');
        $this->dropIndexIfExists('servers', 'servers_updated_at_idx');
        $this->dropIndexIfExists('allocations', 'allocations_node_server_port_idx');
        $this->dropIndexIfExists('user_activities', 'user_activities_created_at_idx');
        $this->dropIndexIfExists('user_activities', 'user_activities_route_created_idx');
        $this->dropIndexIfExists('backups', 'backups_server_created_idx');
        $this->dropIndexIfExists('server_users', 'server_users_user_server_idx');
    }

    /**
     * @param  list<string>  $columns
     */
    private function addIndexIfMissing(string $table, array $columns, string $indexName): void
    {
        if (! Schema::hasTable($table) || Schema::hasIndex($table, $indexName)) {
            return;
        }

        foreach ($columns as $column) {
            if (! Schema::hasColumn($table, $column)) {
                return;
            }
        }

        Schema::table($table, function (Blueprint $blueprint) use ($columns, $indexName): void {
            $blueprint->index($columns, $indexName);
        });
    }

    private function dropIndexIfExists(string $table, string $indexName): void
    {
        if (! Schema::hasTable($table) || ! Schema::hasIndex($table, $indexName)) {
            return;
        }

        Schema::table($table, function (Blueprint $blueprint) use ($indexName): void {
            $blueprint->dropIndex($indexName);
        });
    }
};
