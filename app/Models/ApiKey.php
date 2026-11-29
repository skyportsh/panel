<?php

namespace App\Models;

use Database\Factories\ApiKeyFactory;
use Illuminate\Database\Eloquent\Attributes\Fillable;
use Illuminate\Database\Eloquent\Attributes\Hidden;
use Illuminate\Database\Eloquent\Factories\HasFactory;
use Illuminate\Database\Eloquent\Model;
use Illuminate\Database\Eloquent\Relations\BelongsTo;
use Symfony\Component\HttpFoundation\IpUtils;

#[
    Fillable([
        'user_id',
        'type',
        'identifier',
        'token_hash',
        'name',
        'permissions',
        'allowed_ips',
        'allowed_servers',
        'rate_limit',
        'expires_at',
        'last_used_at',
        'last_used_ip',
        'revoked_at',
    ]),
]
#[Hidden(['token_hash'])]
class ApiKey extends Model
{
    /** @use HasFactory<ApiKeyFactory> */
    use HasFactory;

    public const string TYPE_CLIENT = 'client';

    public const string TYPE_APPLICATION = 'application';

    public const string PREFIX_CLIENT = 'skp_c_';

    public const string PREFIX_APPLICATION = 'skp_a_';

    public const int IDENTIFIER_LENGTH = 16;

    public const int SECRET_LENGTH = 48;

    public function user(): BelongsTo
    {
        return $this->belongsTo(User::class);
    }

    public function prefix(): string
    {
        return $this->type === self::TYPE_APPLICATION
            ? self::PREFIX_APPLICATION
            : self::PREFIX_CLIENT;
    }

    public function maskedToken(): string
    {
        return $this->prefix().$this->identifier.'_••••••••';
    }

    public function isExpired(): bool
    {
        return $this->expires_at !== null && $this->expires_at->isPast();
    }

    public function isRevoked(): bool
    {
        return $this->revoked_at !== null;
    }

    public function isActive(): bool
    {
        return ! $this->isRevoked() && ! $this->isExpired();
    }

    /**
     * @return list<string>
     */
    public function permissionList(): array
    {
        $permissions = $this->permissions;

        return is_array($permissions) ? array_values(array_filter($permissions, 'is_string')) : [];
    }

    public function hasPermission(string $permission): bool
    {
        return self::permissionsSatisfy($this->permissionList(), $permission);
    }

    /**
     * @param  list<string>  $granted
     */
    public static function permissionsSatisfy(array $granted, string $required): bool
    {
        if (in_array('*', $granted, true) || in_array($required, $granted, true)) {
            return true;
        }

        $parts = explode('.', $required);

        if (count($parts) >= 2) {
            // Support group wildcards such as "backup.*" or "admin.servers.*".
            array_pop($parts);
            while ($parts !== []) {
                if (in_array(implode('.', $parts).'.*', $granted, true)) {
                    return true;
                }

                array_pop($parts);
            }
        }

        return false;
    }

    public function allowsServer(int $serverId): bool
    {
        if ($this->type === self::TYPE_APPLICATION) {
            return true;
        }

        $allowed = $this->allowed_servers;

        if ($allowed === null) {
            return true;
        }

        return in_array($serverId, array_map('intval', $allowed), true);
    }

    public function allowsIp(?string $ip): bool
    {
        $allowedIps = $this->allowed_ips;

        if ($allowedIps === null || $allowedIps === []) {
            return true;
        }

        if ($ip === null || $ip === '') {
            return false;
        }

        return IpUtils::checkIp($ip, array_values(array_filter($allowedIps, 'is_string')));
    }

    /**
     * @return array<string, string>
     */
    protected function casts(): array
    {
        return [
            'user_id' => 'integer',
            'permissions' => 'array',
            'allowed_ips' => 'array',
            'allowed_servers' => 'array',
            'rate_limit' => 'integer',
            'expires_at' => 'datetime',
            'last_used_at' => 'datetime',
            'revoked_at' => 'datetime',
        ];
    }
}
