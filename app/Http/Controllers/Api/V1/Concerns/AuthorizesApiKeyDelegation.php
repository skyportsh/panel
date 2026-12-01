<?php

namespace App\Http\Controllers\Api\V1\Concerns;

use App\Models\ApiKey;
use App\Rules\ValidIpOrCidr;
use App\Services\Api\ApiPermissionRegistry;
use Illuminate\Support\Carbon;
use Symfony\Component\HttpFoundation\Response;

trait AuthorizesApiKeyDelegation
{
    protected function apiPermissionRegistry(): ApiPermissionRegistry
    {
        if (property_exists($this, 'permissionRegistry') && $this->permissionRegistry instanceof ApiPermissionRegistry) {
            return $this->permissionRegistry;
        }

        return app(ApiPermissionRegistry::class);
    }

    /**
     * Validate that child key creation/update attributes stay strictly within the parent key's envelope.
     *
     * @param  array<string, mixed>  $attributes
     */
    protected function validateDelegatedKeyEnvelope(
        ApiKey $currentKey,
        string $expectedType,
        array $attributes,
        bool $isCreate,
    ): ?string {
        if (isset($attributes['permissions']) && is_array($attributes['permissions'])) {
            if (! $this->apiPermissionRegistry()->isSubsetOf(
                $expectedType,
                $attributes['permissions'],
                $currentKey->permissionList(),
            )) {
                return 'Cannot grant permissions beyond the authenticating API key.';
            }
        }

        if ($expectedType === ApiKey::TYPE_CLIENT && $currentKey->allowed_servers !== null) {
            if ($isCreate || array_key_exists('allowed_servers', $attributes)) {
                $requestedServers = $attributes['allowed_servers'] ?? null;

                if (
                    ! is_array($requestedServers)
                    || array_diff(array_map('intval', $requestedServers), array_map('intval', $currentKey->allowed_servers)) !== []
                ) {
                    return 'Cannot scope an API key to servers outside the authenticating API key.';
                }
            }
        }

        $ipConstraints = [];

        if ($currentKey->allowed_ips !== null) {
            $ipConstraints[] = $currentKey->allowed_ips;
        }

        foreach ($currentKey->ancestorIpAllowlists() as $ancestorList) {
            $ipConstraints[] = $ancestorList;
        }

        if ($ipConstraints !== []) {
            if (in_array([], $ipConstraints, true)) {
                return 'An API key with an empty IP allowlist cannot delegate IP access.';
            }

            if ($isCreate || array_key_exists('allowed_ips', $attributes)) {
                $requestedIps = $attributes['allowed_ips'] ?? null;

                if (! is_array($requestedIps) || $requestedIps === []) {
                    return 'Cannot scope an API key outside the authenticating API key IP allowlist.';
                }

                foreach ($ipConstraints as $parentList) {
                    if (! ValidIpOrCidr::isListContained($requestedIps, $parentList)) {
                        return 'Cannot scope an API key outside the authenticating API key IP allowlist.';
                    }
                }
            }
        }

        if ($currentKey->expires_at !== null) {
            if ($isCreate || array_key_exists('expires_at', $attributes)) {
                $requestedExpiry = $attributes['expires_at'] ?? null;

                if (
                    $requestedExpiry === null
                    || Carbon::parse($requestedExpiry)->greaterThan($currentKey->expires_at)
                ) {
                    return 'Cannot extend an API key beyond the expiration of the authenticating API key.';
                }
            }
        }

        if ($isCreate || array_key_exists('rate_limit', $attributes)) {
            $requestedRate = $attributes['rate_limit'] ?? null;

            if ($currentKey->rate_limit !== null) {
                if ($requestedRate === null || (int) $requestedRate > $currentKey->rate_limit) {
                    return 'Cannot exceed the rate limit of the authenticating API key.';
                }
            } elseif ($requestedRate !== null && (int) $requestedRate > $currentKey->effectiveRateLimit()) {
                return 'Cannot exceed the effective rate limit of the authenticating API key.';
            }
        }

        return null;
    }

    /**
     * Ensure an existing target API key sits entirely within the authenticating key's type and constraint envelope.
     */
    protected function ensureTargetKeyWithinDelegationEnvelope(
        ApiKey $currentKey,
        ApiKey $targetKey,
        string $expectedType,
    ): void {
        abort_unless(
            $targetKey->type === $expectedType,
            Response::HTTP_FORBIDDEN,
            sprintf('This endpoint only permits managing %s API keys.', $expectedType),
        );

        abort_unless(
            $this->apiPermissionRegistry()->isSubsetOf(
                $expectedType,
                $targetKey->permissionList(),
                $currentKey->permissionList(),
            ),
            Response::HTTP_FORBIDDEN,
            'Cannot modify or revoke an API key with broader permissions than the authenticating key.',
        );

        if ($expectedType === ApiKey::TYPE_CLIENT && $currentKey->allowed_servers !== null) {
            $targetServers = $targetKey->allowed_servers;

            abort_if(
                $targetServers === null
                || array_diff(array_map('intval', $targetServers), array_map('intval', $currentKey->allowed_servers)) !== [],
                Response::HTTP_FORBIDDEN,
                'Cannot modify or revoke an API key scoped outside the authenticating key.',
            );
        }

        $ipConstraints = [];

        if ($currentKey->allowed_ips !== null) {
            $ipConstraints[] = $currentKey->allowed_ips;
        }

        foreach ($currentKey->ancestorIpAllowlists() as $ancestorList) {
            $ipConstraints[] = $ancestorList;
        }

        if ($ipConstraints !== []) {
            abort_if(
                in_array([], $ipConstraints, true)
                || $targetKey->allowed_ips === null
                || $targetKey->allowed_ips === [],
                Response::HTTP_FORBIDDEN,
                'Cannot modify or revoke an API key with a broader IP allowlist than the authenticating key.',
            );

            foreach ($ipConstraints as $parentList) {
                abort_unless(
                    ValidIpOrCidr::isListContained($targetKey->allowed_ips, $parentList),
                    Response::HTTP_FORBIDDEN,
                    'Cannot modify or revoke an API key with a broader IP allowlist than the authenticating key.',
                );
            }
        }

        if ($currentKey->expires_at !== null) {
            abort_if(
                $targetKey->expires_at === null
                || $targetKey->expires_at->greaterThan($currentKey->expires_at),
                Response::HTTP_FORBIDDEN,
                'Cannot modify or revoke an API key that outlives the authenticating key.',
            );
        }

        if ($currentKey->rate_limit !== null) {
            abort_if(
                $targetKey->rate_limit === null
                || $targetKey->rate_limit > $currentKey->rate_limit,
                Response::HTTP_FORBIDDEN,
                'Cannot modify or revoke an API key with a higher rate limit than the authenticating key.',
            );
        }
    }
}
