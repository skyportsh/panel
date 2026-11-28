<?php

use Illuminate\Database\Migrations\Migration;
use Illuminate\Database\Schema\Blueprint;
use Illuminate\Support\Facades\Schema;

return new class extends Migration
{
    /**
     * Run the migrations.
     */
    public function up(): void
    {
        Schema::create('server_databases', function (Blueprint $table) {
            $table->id();
            $table->foreignId('server_id')->constrained()->cascadeOnDelete();
            $table->foreignId('database_host_id')->constrained('database_hosts')->restrictOnDelete();
            $table->string('name', 48);
            $table->string('database', 64);
            $table->string('username', 32);
            $table->string('remote')->default('%');
            $table->text('password');
            $table->timestamps();

            $table->unique(['database_host_id', 'database']);
            $table->unique(['database_host_id', 'username']);
            $table->index('server_id');
        });
    }

    /**
     * Reverse the migrations.
     */
    public function down(): void
    {
        Schema::dropIfExists('server_databases');
    }
};
