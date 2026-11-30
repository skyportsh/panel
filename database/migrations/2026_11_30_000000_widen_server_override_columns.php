<?php

use Illuminate\Database\Migrations\Migration;
use Illuminate\Database\Schema\Blueprint;
use Illuminate\Support\Facades\Schema;

/**
 * The override columns were created as VARCHAR(255) while the startup request
 * validation accepts up to 1000 (startup command) and 500 (docker image)
 * characters, so longer values passed validation and then failed on MySQL with
 * "Data too long for column".
 */
return new class extends Migration
{
    public function up(): void
    {
        Schema::table('servers', function (Blueprint $table) {
            $table->text('startup_command_override')->nullable()->change();
            $table->string('docker_image_override', 500)->nullable()->change();
        });
    }

    public function down(): void
    {
        Schema::table('servers', function (Blueprint $table) {
            $table->string('startup_command_override')->nullable()->change();
            $table->string('docker_image_override')->nullable()->change();
        });
    }
};
