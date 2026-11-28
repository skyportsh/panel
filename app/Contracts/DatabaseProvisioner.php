<?php

namespace App\Contracts;

use App\Models\DatabaseHost;
use App\Models\ServerDatabase;

interface DatabaseProvisioner
{
    public function testConnection(DatabaseHost $host): void;

    public function createDatabase(DatabaseHost $host, ServerDatabase $database, string $plainPassword): void;

    public function rotatePassword(DatabaseHost $host, ServerDatabase $database, string $newPlainPassword): void;

    public function dropDatabase(DatabaseHost $host, ServerDatabase $database): void;
}
