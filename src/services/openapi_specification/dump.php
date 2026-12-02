<?php

/*
 * Regenerates the JSON data of `openapi_specification.rs` and `api_permission_registry.rs` from
 * the PHP panel's OpenApiSpecificationService and ApiPermissionRegistry, without booting Laravel:
 *
 *     php src/services/openapi_specification/dump.php /path/to/php-panel/vendor/autoload.php
 *
 * The specification is dumped with `api.expose_version` on and placeholders for the panel URL and
 * version, which the Rust side fills in (or redacts) per request.
 */

function config($key = null, $default = null)
{
    return match ($key) {
        'api.expose_version' => true,
        'api.version' => 'v1',
        'app.url' => '__SKYPORT_APP_URL__',
        'app.version' => '__SKYPORT_VERSION__',
        'app.protocol_version' => 3,
        default => $default,
    };
}

$root = dirname(__DIR__, 3);
$loader = require $argv[1] ?? "{$root}/vendor/autoload.php";
$loader->addPsr4('App\\', "{$root}/app/", true);

$registry = new App\Services\Api\ApiPermissionRegistry;
$openApi = new App\Services\Api\OpenApiSpecificationService(new App\Services\PanelVersionService, $registry);
$flags = JSON_UNESCAPED_SLASHES | JSON_UNESCAPED_UNICODE;

file_put_contents(__DIR__.'/openapi.json', json_encode($openApi->build(), $flags));
file_put_contents(__DIR__.'/catalog.json', json_encode($openApi->catalogForUi(), $flags));
file_put_contents(dirname(__DIR__).'/api_permission_registry/permission_groups.json', json_encode([
    'client' => $registry->clientPermissionGroups(),
    'application' => $registry->applicationPermissionGroups(),
], $flags));
