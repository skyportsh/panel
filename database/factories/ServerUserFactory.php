<?php

namespace Database\Factories;

use App\Models\Server;
use App\Models\ServerUser;
use App\Models\User;
use Illuminate\Database\Eloquent\Factories\Factory;

/**
 * @extends Factory<ServerUser>
 */
class ServerUserFactory extends Factory
{
    public function definition(): array
    {
        return [
            'server_id' => Server::factory(),
            'user_id' => User::factory(),
            'email' => function (array $attributes): string {
                $userId = $attributes['user_id'] ?? null;

                if ($userId !== null) {
                    $user = User::query()->find($userId);

                    if ($user !== null) {
                        return mb_strtolower($user->email);
                    }
                }

                return mb_strtolower(fake()->unique()->safeEmail());
            },
            'permissions' => ServerUser::availablePermissions(),
        ];
    }
}
