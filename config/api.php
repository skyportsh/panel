<?php

return [
    /*
    |--------------------------------------------------------------------------
    | API Version & Prefixes
    |--------------------------------------------------------------------------
    */
    'version' => 'v1',

    'prefixes' => [
        'client' => 'skp_c_',
        'application' => 'skp_a_',
    ],

    'expose_version' => ($exposeVersion = env('API_EXPOSE_VERSION', env('SKYPORT_API_EXPOSE_VERSION'))) !== null
        ? filter_var($exposeVersion, FILTER_VALIDATE_BOOLEAN)
        : env('APP_ENV', 'production') !== 'production',

    'public_docs_enabled' => filter_var(
        env('API_PUBLIC_DOCS_ENABLED', env('SKYPORT_API_PUBLIC_DOCS', true)),
        FILTER_VALIDATE_BOOLEAN,
    ),

    'trusted_proxies' => (static function (): array|string {
        $raw = trim((string) env('TRUSTED_PROXIES', ''));

        if ($raw === '') {
            return [];
        }

        if ($raw === '*') {
            return '*';
        }

        return array_values(array_filter(array_map('trim', explode(',', $raw))));
    })(),

    /*
    |--------------------------------------------------------------------------
    | Authentication & Performance Caching
    |--------------------------------------------------------------------------
    */
    'cache_ttl_seconds' => (int) env('SKYPORT_API_CACHE_TTL', 60),

    'negative_cache_ttl_seconds' => (int) env('SKYPORT_API_NEGATIVE_CACHE_TTL', 5),

    'last_used_debounce_seconds' => (int) env('SKYPORT_API_LAST_USED_DEBOUNCE', 60),

    /*
    |--------------------------------------------------------------------------
    | Rate Limiting (Requests Per Minute)
    |--------------------------------------------------------------------------
    */
    'rate_limits' => [
        'client' => (int) env('SKYPORT_API_CLIENT_RATE_LIMIT', 120),
        'application' => (int) env('SKYPORT_API_APP_RATE_LIMIT', 300),
        'unauthenticated' => (int) env('SKYPORT_API_UNAUTH_RATE_LIMIT', 30),
        'auth_failures_per_ip' => (int) env('SKYPORT_API_AUTH_FAIL_IP_LIMIT', 30),
        'auth_failures_per_identifier' => (int) env('SKYPORT_API_AUTH_FAIL_ID_LIMIT', 15),
        'max_custom' => (int) env('SKYPORT_API_MAX_CUSTOM_RATE_LIMIT', 2000),
        'docs' => (int) env('SKYPORT_API_DOCS_RATE_LIMIT', 120),
    ],

    /*
    |--------------------------------------------------------------------------
    | Pagination & Query Bounds
    |--------------------------------------------------------------------------
    */
    'pagination' => [
        'default_per_page' => 25,
        'max_per_page' => 100,
    ],

    'limits' => [
        'max_bulk_items' => 100,
        'max_allowed_ips' => 50,
        'max_allowed_servers' => 250,
        'max_keys_per_user' => 50,
        'max_allocation_range' => 1000,
    ],
];
