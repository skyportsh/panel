<?php

namespace Database\Factories;

use App\Models\DatabaseHost;
use App\Models\Server;
use App\Models\ServerDatabase;
use Illuminate\Database\Eloquent\Factories\Factory;
use Illuminate\Support\Str;

/**
 * @extends Factory<ServerDatabase>
 */
class ServerDatabaseFactory extends Factory
{
    public function definition(): array
    {
        $suffix = fake()->unique()->lexify('db_??????');

        return [
            'server_id' => Server::factory(),
            'database_host_id' => DatabaseHost::factory(),
            'name' => $suffix,
            'database' => 's1_'.$suffix,
            'username' => 'u1_'.Str::lower(Str::random(10)),
            'remote' => '%',
            'password' => Str::password(24, letters: true, numbers: true, symbols: false),
        ];
    }
}
