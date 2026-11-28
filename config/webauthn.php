<?php

return [
    'rp_id' => env('WEBAUTHN_RP_ID'),

    'allowed_origins' => array_values(array_filter(array_map(
        static fn (string $origin): string => trim($origin),
        explode(',', (string) env('WEBAUTHN_ALLOWED_ORIGINS', '')),
    ))),
];
