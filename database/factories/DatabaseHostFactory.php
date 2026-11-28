<?php

namespace Database\Factories;

use App\Models\DatabaseHost;
use Illuminate\Database\Eloquent\Factories\Factory;
use Illuminate\Support\Str;

/**
 * @extends Factory<DatabaseHost>
 */
class DatabaseHostFactory extends Factory
{
    public function definition(): array
    {
        return [
            'name' => fake()->unique()->words(2, true),
            'host' => '127.0.0.1',
            'port' => 3306,
            'username' => 'skyport_admin',
            'password' => Str::password(24, letters: true, numbers: true, symbols: false),
            'max_databases' => null,
            'node_id' => null,
        ];
    }
}
