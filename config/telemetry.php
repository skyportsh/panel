<?php

return [
    'enabled' => env('SKYPORT_TELEMETRY_ENABLED'),
    'endpoint' => env('SKYPORT_TELEMETRY_ENDPOINT', 'https://telemetry.skyport.dev/v1/report'),
];
