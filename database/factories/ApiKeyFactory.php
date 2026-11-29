<?php

namespace Database\Factories;

use App\Models\ApiKey;
use App\Models\User;
use Illuminate\Database\Eloquent\Factories\Factory;
use Illuminate\Support\Str;

/**
 * @extends Factory<ApiKey>
 */
class ApiKeyFactory extends Factory
{
    protected $model = ApiKey::class;

    /**
     * @return array<string, mixed>
     */
    public function definition(): array
    {
        $secret = Str::random(ApiKey::SECRET_LENGTH);

        return [
            'user_id' => User::factory(),
            'parent_id' => null,
            'type' => ApiKey::TYPE_CLIENT,
            'identifier' => Str::random(ApiKey::IDENTIFIER_LENGTH),
            'token_hash' => hash('sha256', $secret),
            'name' => fake()->words(3, true),
            'permissions' => ['*'],
            'allowed_ips' => null,
            'allowed_servers' => null,
            'rate_limit' => null,
            'expires_at' => null,
            'last_used_at' => null,
            'last_used_ip' => null,
            'revoked_at' => null,
        ];
    }

    public function client(): static
    {
        return $this->state(fn (): array => ['type' => ApiKey::TYPE_CLIENT]);
    }

    public function application(): static
    {
        return $this->state(fn (): array => ['type' => ApiKey::TYPE_APPLICATION]);
    }

    /**
     * @param  list<string>  $permissions
     */
    public function withPermissions(array $permissions): static
    {
        return $this->state(fn (): array => ['permissions' => $permissions]);
    }

    /**
     * @param  list<string>  $ips
     */
    public function withAllowedIps(array $ips): static
    {
        return $this->state(fn (): array => ['allowed_ips' => $ips]);
    }

    /**
     * @param  list<int>  $serverIds
     */
    public function withAllowedServers(array $serverIds): static
    {
        return $this->state(fn (): array => ['allowed_servers' => $serverIds]);
    }

    public function expired(): static
    {
        return $this->state(fn (): array => ['expires_at' => now()->subMinute()]);
    }

    public function revoked(): static
    {
        return $this->state(fn (): array => ['revoked_at' => now()->subMinute()]);
    }

    public function withSecret(string $secret): static
    {
        return $this->state(fn (): array => [
            'token_hash' => hash('sha256', $secret),
        ]);
    }
}
