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

    /*
    |--------------------------------------------------------------------------
    | Authentication & Performance Caching
    |--------------------------------------------------------------------------
    */
    'cache_ttl_seconds' => (int) env('SKYPORT_API_CACHE_TTL', 60),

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
    ],
];
