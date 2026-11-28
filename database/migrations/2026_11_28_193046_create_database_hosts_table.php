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
        Schema::create('database_hosts', function (Blueprint $table) {
            $table->id();
            $table->string('name');
            $table->string('host', 253);
            $table->unsignedInteger('port')->default(3306);
            $table->string('username');
            $table->text('password');
            $table->unsignedInteger('max_databases')->nullable();
            $table->foreignId('node_id')->nullable()->constrained()->nullOnDelete();
            $table->timestamps();
        });
    }

    /**
     * Reverse the migrations.
     */
    public function down(): void
    {
        Schema::dropIfExists('database_hosts');
    }
};
