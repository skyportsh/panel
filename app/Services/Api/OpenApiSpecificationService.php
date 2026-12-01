<?php

namespace App\Services\Api;

use App\Models\ApiKey;
use App\Services\PanelVersionService;

class OpenApiSpecificationService
{
    public function __construct(
        private PanelVersionService $panelVersionService,
        private ApiPermissionRegistry $permissionRegistry,
    ) {}

    /**
     * Build the complete OpenAPI 3.1.0 specification array.
     *
     * @return array<string, mixed>
     */
    public function build(): array
    {
        $paths = [];

        foreach ($this->endpointCatalog() as $endpoint) {
            $path = $endpoint['path'];
            $method = strtolower($endpoint['method']);
            $paths[$path][$method] = $this->buildOperation($endpoint);
        }

        $exposeVersion = (bool) config('api.expose_version', false);

        return [
            'openapi' => '3.1.0',
            'info' => [
                'title' => 'Skyport Panel API',
                'version' => $exposeVersion ? $this->panelVersionService->current() : (string) config('api.version', 'v1'),
                'summary' => 'Comprehensive Client & Application REST API with fine-grained API key permissions.',
                'description' => implode("\n\n", [
                    'Skyport exposes a dual-tier REST API inspired by Pterodactyl while adding granular resource.action permissions, CIDR IP allowlisting, server-scoped Client keys, parent-child key inheritance, cursor pagination, and Octane-safe response caching.',
                    '### Authentication',
                    '- **Client API** (`/api/v1/client/*`): Authenticate with a Client API key (`Authorization: Bearer skp_c_<identifier>_<secret>`). Effective permissions equal the intersection of the user\'s panel/subuser access and the API key\'s granted permissions & allowed servers.',
                    '- **Application API** (`/api/v1/application/*`): Authenticate with an Application API key (`Authorization: Bearer skp_a_<identifier>_<secret>`) owned by an active administrator account.',
                    '### Large Infrastructure & Performance',
                    '- Supports both offset (`?page=1&per_page=25`) and `O(1)` keyset cursor pagination (`?pagination=cursor&cursor=...&per_page=100`).',
                    '- Supports selective eager loading (`?include=...`) and bounded bulk actions (up to 100 IDs per request).',
                    '- Emits `X-RateLimit-Limit`, `X-RateLimit-Remaining`, `Retry-After` (429), and `X-Request-Id` headers.',
                ]),
                ...($exposeVersion ? ['x-protocol-version' => $this->panelVersionService->protocol()] : []),
            ],
            'servers' => [
                [
                    'url' => rtrim((string) config('app.url', 'http://localhost'), '/'),
                    'description' => 'Configured Skyport Panel URL',
                ],
                [
                    'url' => '/',
                    'description' => 'Relative Panel Origin',
                ],
            ],
            'tags' => $this->tags(),
            'paths' => $paths,
            'components' => [
                'securitySchemes' => [
                    'ClientApiKey' => [
                        'type' => 'http',
                        'scheme' => 'bearer',
                        'bearerFormat' => 'skp_c_<identifier>_<secret>',
                        'description' => 'Client API key for account and server operations.',
                    ],
                    'ApplicationApiKey' => [
                        'type' => 'http',
                        'scheme' => 'bearer',
                        'bearerFormat' => 'skp_a_<identifier>_<secret>',
                        'description' => 'Administrator Application API key for infrastructure and panel administration.',
                    ],
                ],
                'schemas' => $this->schemas(),
            ],
            'x-permission-groups' => [
                'client' => $this->permissionRegistry->clientPermissionGroups(),
                'application' => $this->permissionRegistry->applicationPermissionGroups(),
            ],
        ];
    }

    /**
     * Build compact endpoint catalog for the interactive UI docs page.
     *
     * @return list<array<string, mixed>>
     */
    public function catalogForUi(): array
    {
        return array_map(function (array $endpoint): array {
            $path = $endpoint['path'];
            $queryParams = array_values(array_filter(
                $this->resolveParameters($endpoint),
                static fn (array $p): bool => ($p['in'] ?? '') === 'query',
            ));

            return [
                'method' => strtoupper($endpoint['method']),
                'path' => $path,
                'tag' => $endpoint['tag'],
                'scope' => $endpoint['scope'],
                'operationId' => $endpoint['operationId'],
                'summary' => $endpoint['summary'],
                'description' => $endpoint['description'],
                'permission' => $endpoint['permission'],
                'status' => $endpoint['status'] ?? 200,
                'queryParams' => array_map(static fn (array $p): array => [
                    'name' => $p['name'],
                    'type' => $p['schema']['type'] ?? 'string',
                    'description' => $p['description'] ?? '',
                ], $queryParams),
                'requestExample' => $endpoint['requestExample'] ?? null,
                'responseExample' => $endpoint['responseExample'] ?? null,
            ];
        }, $this->endpointCatalog());
    }

    /**
     * @param  array<string, mixed>  $endpoint
     * @return array<string, mixed>
     */
    private function buildOperation(array $endpoint): array
    {
        $status = (string) ($endpoint['status'] ?? 200);
        $scope = $endpoint['scope'];

        $operation = [
            'tags' => [$endpoint['tag']],
            'operationId' => $endpoint['operationId'],
            'summary' => $endpoint['summary'],
            'description' => $endpoint['description'],
            'x-api-scope' => $scope,
        ];

        if ($endpoint['permission'] !== null) {
            $operation['x-required-permission'] = $endpoint['permission'];
        }

        if ($scope === ApiKey::TYPE_CLIENT) {
            $operation['security'] = [['ClientApiKey' => []]];
        } elseif ($scope === ApiKey::TYPE_APPLICATION) {
            $operation['security'] = [['ApplicationApiKey' => []]];
        }

        $parameters = $this->resolveParameters($endpoint);
        if ($parameters !== []) {
            $operation['parameters'] = $parameters;
        }

        if (isset($endpoint['requestSchema']) || isset($endpoint['requestExample'])) {
            $contentType = $endpoint['contentType'] ?? 'application/json';
            $schema = $endpoint['requestSchema'] ?? (
                is_array($endpoint['requestExample'] ?? null)
                    ? $this->inferRequestSchema($endpoint['requestExample'])
                    : ['type' => 'object']
            );

            $operation['requestBody'] = [
                'required' => true,
                'content' => [
                    $contentType => [
                        'schema' => $schema,
                        ...(isset($endpoint['requestExample']) ? ['example' => $endpoint['requestExample']] : []),
                    ],
                ],
            ];
        }

        $responses = [
            $status => $this->successResponseDefinition($endpoint, $status),
        ];

        if ($scope === 'public') {
            $responses['429'] = $this->errorResponseRef('Rate limit exceeded. Check Retry-After header.');
        } else {
            $responses['401'] = $this->errorResponseRef('Missing, invalid, expired, or revoked API key.');
            $responses['403'] = $this->errorResponseRef('Insufficient API key permission, IP restriction, server scope denial, or suspended account.');
            $responses['429'] = $this->errorResponseRef('Rate limit exceeded. Check Retry-After header.');
        }

        if (in_array(strtoupper($endpoint['method']), ['POST', 'PUT', 'PATCH', 'DELETE'], true)) {
            $responses['422'] = $this->errorResponseRef('Validation or domain constraint error.');
        }

        $operation['responses'] = $responses;

        return $operation;
    }

    /**
     * @param  array<string, mixed>  $endpoint
     * @return list<array<string, mixed>>
     */
    private function resolveParameters(array $endpoint): array
    {
        $params = [];

        if (preg_match_all('/\{([^}]+)\}/', $endpoint['path'], $matches)) {
            foreach ($matches[1] as $paramName) {
                $isString = in_array($paramName, ['session', 'key'], true);
                $params[] = [
                    'name' => $paramName,
                    'in' => 'path',
                    'required' => true,
                    'schema' => ['type' => $isString ? 'string' : 'integer'],
                    'description' => sprintf('Identifier for %s.', $paramName),
                ];
            }
        }

        if ($endpoint['paginated'] ?? false) {
            $params[] = [
                'name' => 'page',
                'in' => 'query',
                'required' => false,
                'schema' => ['type' => 'integer', 'minimum' => 1, 'default' => 1],
                'description' => 'Page number when using offset pagination.',
            ];
            $params[] = [
                'name' => 'per_page',
                'in' => 'query',
                'required' => false,
                'schema' => ['type' => 'integer', 'minimum' => 1, 'maximum' => 100, 'default' => 25],
                'description' => 'Items per page (clamped between 1 and 100).',
            ];
            $params[] = [
                'name' => 'pagination',
                'in' => 'query',
                'required' => false,
                'schema' => ['type' => 'string', 'enum' => ['offset', 'cursor']],
                'description' => 'Use "cursor" for O(1) keyset pagination on large datasets.',
            ];
            $params[] = [
                'name' => 'cursor',
                'in' => 'query',
                'required' => false,
                'schema' => ['type' => 'string'],
                'description' => 'Opaque cursor token returned by meta.pagination.next_cursor.',
            ];
        }

        foreach ($endpoint['query'] ?? [] as $q) {
            $params[] = [
                'name' => $q['name'],
                'in' => 'query',
                'required' => $q['required'] ?? false,
                'schema' => ['type' => $q['type'] ?? 'string'],
                'description' => $q['description'] ?? '',
            ];
        }

        return $params;
    }

    /**
     * @param  array<string, mixed>  $endpoint
     * @return array<string, mixed>
     */
    private function successResponseDefinition(array $endpoint, string $status): array
    {
        if ($status === '204') {
            return ['description' => 'Operation completed with no content.'];
        }

        if ($endpoint['binary'] ?? false) {
            return [
                'description' => 'Streamed binary or plain-text payload.',
                'content' => [
                    $endpoint['binaryMime'] ?? 'application/octet-stream' => [
                        'schema' => ['type' => 'string', 'format' => 'binary'],
                    ],
                ],
            ];
        }

        if (isset($endpoint['responseSchemaRef'])) {
            $schema = ['$ref' => '#/components/schemas/'.$endpoint['responseSchemaRef']];
        } else {
            $schema = (($endpoint['paginated'] ?? false) || ($endpoint['list'] ?? false))
                ? ['$ref' => '#/components/schemas/ListResponse']
                : ['$ref' => '#/components/schemas/ResourceResponse'];
        }

        return [
            'description' => 'Successful response.',
            'content' => [
                'application/json' => [
                    'schema' => $schema,
                    ...(isset($endpoint['responseExample']) ? ['example' => $endpoint['responseExample']] : []),
                ],
            ],
        ];
    }

    /**
     * @return array<string, mixed>
     */
    private function errorResponseRef(string $description): array
    {
        return [
            'description' => $description,
            'content' => [
                'application/json' => [
                    'schema' => ['$ref' => '#/components/schemas/ErrorResponse'],
                ],
            ],
        ];
    }

    /**
     * @return list<array{name: string, description: string}>
     */
    private function tags(): array
    {
        return [
            ['name' => 'System', 'description' => 'Public API health and OpenAPI 3.1 schema discovery.'],
            ['name' => 'Client Account', 'description' => 'Account profile, password, sessions, activity, and personal Client API keys.'],
            ['name' => 'Client Servers', 'description' => 'Server discovery, WebSocket console credentials, and power control.'],
            ['name' => 'Client Files', 'description' => 'Remote daemon filesystem browsing, editing, uploads, and archive operations.'],
            ['name' => 'Client Backups', 'description' => 'Server backup lifecycle, streaming downloads, and restores.'],
            ['name' => 'Client Databases', 'description' => 'Managed server MySQL/MariaDB database provisioning and credential rotation.'],
            ['name' => 'Client Networking', 'description' => 'Allocations, firewall rules, and private node interconnects.'],
            ['name' => 'Client Workflows', 'description' => 'Server automation workflow graphs.'],
            ['name' => 'Client Subusers', 'description' => 'Non-enumerating subuser access & permission management.'],
            ['name' => 'Client Settings', 'description' => 'Server rename and Docker runtime image management.'],
            ['name' => 'Application Overview', 'description' => 'Global panel stats and full permission matrix.'],
            ['name' => 'Application Users', 'description' => 'Administrator user lifecycle and suspension controls.'],
            ['name' => 'Application Locations', 'description' => 'Geographic datacenter locations.'],
            ['name' => 'Application Nodes', 'description' => 'Daemon node management, enrollment tokens, and port allocation pools.'],
            ['name' => 'Application Cargo & Depot', 'description' => 'Cargo definitions (.cargofile/Pterodactyl eggs) and Depot catalog installs.'],
            ['name' => 'Application Servers', 'description' => 'Server provisioning, startup overrides, transfers, and deletion.'],
            ['name' => 'Application Database Hosts', 'description' => 'Managed database host configuration and connectivity tests.'],
            ['name' => 'Application System', 'description' => 'Audit logs, global panel settings, and API key administration.'],
        ];
    }

    /**
     * @return array<string, mixed>
     */
    /**
     * Infer a structured JSON Schema from a request example payload when explicit schema is omitted.
     *
     * @return array<string, mixed>
     */
    private function inferRequestSchema(mixed $value): array
    {
        if (is_bool($value)) {
            return ['type' => 'boolean'];
        }

        if (is_int($value)) {
            return ['type' => 'integer'];
        }

        if (is_float($value)) {
            return ['type' => 'number'];
        }

        if (is_array($value)) {
            if ($value === []) {
                return ['type' => 'array', 'items' => ['type' => 'string']];
            }

            if (array_is_list($value)) {
                return [
                    'type' => 'array',
                    'items' => $this->inferRequestSchema($value[0]),
                ];
            }

            $properties = [];
            foreach ($value as $key => $item) {
                $properties[(string) $key] = $this->inferRequestSchema($item);
            }

            return [
                'type' => 'object',
                'properties' => $properties,
            ];
        }

        return ['type' => 'string'];
    }

    /**
     * @return array<string, mixed>
     */
    private function schemas(): array
    {
        return [
            'OpenApiDocument' => [
                'type' => 'object',
                'required' => ['openapi', 'info', 'paths', 'components'],
                'properties' => [
                    'openapi' => ['type' => 'string'],
                    'info' => ['type' => 'object', 'additionalProperties' => true],
                    'servers' => ['type' => 'array', 'items' => ['type' => 'object', 'additionalProperties' => true]],
                    'tags' => ['type' => 'array', 'items' => ['type' => 'object', 'additionalProperties' => true]],
                    'paths' => ['type' => 'object', 'additionalProperties' => true],
                    'components' => ['type' => 'object', 'additionalProperties' => true],
                ],
            ],
            'ResourceResponse' => [
                'type' => 'object',
                'required' => ['object', 'attributes'],
                'properties' => [
                    'object' => ['type' => 'string'],
                    'attributes' => ['type' => 'object', 'additionalProperties' => true],
                    'meta' => ['type' => 'object', 'additionalProperties' => true],
                ],
            ],
            'ListResponse' => [
                'type' => 'object',
                'required' => ['object', 'data', 'meta'],
                'properties' => [
                    'object' => ['type' => 'string', 'const' => 'list'],
                    'data' => [
                        'type' => 'array',
                        'items' => ['$ref' => '#/components/schemas/ResourceResponse'],
                    ],
                    'meta' => [
                        'type' => 'object',
                        'properties' => [
                            'pagination' => [
                                'type' => 'object',
                                'properties' => [
                                    'mode' => ['type' => 'string', 'enum' => ['offset', 'cursor', 'collection']],
                                    'total' => ['type' => 'integer'],
                                    'count' => ['type' => 'integer'],
                                    'per_page' => ['type' => 'integer'],
                                    'current_page' => ['type' => 'integer'],
                                    'total_pages' => ['type' => 'integer'],
                                    'next_cursor' => ['type' => ['string', 'null']],
                                    'previous_cursor' => ['type' => ['string', 'null']],
                                    'has_more_pages' => ['type' => 'boolean'],
                                ],
                            ],
                        ],
                    ],
                ],
            ],
            'ErrorItem' => [
                'type' => 'object',
                'required' => ['code', 'status', 'detail'],
                'properties' => [
                    'code' => ['type' => 'string'],
                    'status' => ['type' => 'string'],
                    'detail' => ['type' => 'string'],
                    'source' => [
                        'type' => 'object',
                        'properties' => [
                            'field' => ['type' => 'string'],
                        ],
                    ],
                ],
            ],
            'ErrorResponse' => [
                'type' => 'object',
                'required' => ['message', 'errors'],
                'properties' => [
                    'message' => ['type' => 'string'],
                    'errors' => [
                        'type' => 'array',
                        'items' => ['$ref' => '#/components/schemas/ErrorItem'],
                    ],
                ],
            ],
            'HealthResponse' => [
                'type' => 'object',
                'required' => ['object', 'attributes'],
                'properties' => [
                    'object' => ['type' => 'string', 'const' => 'health'],
                    'attributes' => [
                        'type' => 'object',
                        'required' => ['status', 'api_version'],
                        'properties' => [
                            'status' => ['type' => 'string'],
                            'api_version' => ['type' => 'string'],
                            'panel_version' => ['type' => 'string'],
                            'protocol_version' => ['type' => 'integer'],
                        ],
                    ],
                ],
            ],
            'UserResponse' => [
                'type' => 'object',
                'required' => ['object', 'attributes'],
                'properties' => [
                    'object' => ['type' => 'string', 'const' => 'user'],
                    'attributes' => [
                        'type' => 'object',
                        'required' => ['id', 'name', 'email', 'is_admin'],
                        'properties' => [
                            'id' => ['type' => 'integer'],
                            'name' => ['type' => 'string'],
                            'email' => ['type' => 'string', 'format' => 'email'],
                            'is_admin' => ['type' => 'boolean'],
                            'is_suspended' => ['type' => 'boolean'],
                            'email_verified_at' => ['type' => ['string', 'null'], 'format' => 'date-time'],
                            'two_factor_enabled' => ['type' => 'boolean'],
                        ],
                    ],
                ],
            ],
            'ApiKeyResponse' => [
                'type' => 'object',
                'required' => ['object', 'attributes'],
                'properties' => [
                    'object' => ['type' => 'string', 'const' => 'api_key'],
                    'attributes' => [
                        'type' => 'object',
                        'required' => ['id', 'type', 'identifier', 'name', 'permissions'],
                        'properties' => [
                            'id' => ['type' => 'integer'],
                            'type' => ['type' => 'string', 'enum' => ['client', 'application']],
                            'identifier' => ['type' => 'string'],
                            'name' => ['type' => 'string'],
                            'permissions' => ['type' => 'array', 'items' => ['type' => 'string']],
                            'allowed_ips' => ['type' => ['array', 'null'], 'items' => ['type' => 'string']],
                            'allowed_servers' => ['type' => ['array', 'null'], 'items' => ['type' => 'integer']],
                            'rate_limit' => ['type' => ['integer', 'null']],
                            'is_revoked' => ['type' => 'boolean'],
                        ],
                    ],
                    'meta' => ['type' => 'object', 'additionalProperties' => true],
                ],
            ],
            'ClientServerResponse' => [
                'type' => 'object',
                'required' => ['object', 'attributes'],
                'properties' => [
                    'object' => ['type' => 'string', 'const' => 'server'],
                    'attributes' => [
                        'type' => 'object',
                        'required' => ['id', 'name', 'status', 'is_owner', 'limits', 'feature_limits', 'allowed_power_actions'],
                        'properties' => [
                            'id' => ['type' => 'integer'],
                            'name' => ['type' => 'string'],
                            'status' => ['type' => 'string'],
                            'is_owner' => ['type' => 'boolean'],
                            'limits' => [
                                'type' => 'object',
                                'required' => ['memory_mib', 'cpu_limit', 'disk_mib'],
                                'properties' => [
                                    'memory_mib' => ['type' => 'integer'],
                                    'cpu_limit' => ['type' => 'integer'],
                                    'disk_mib' => ['type' => 'integer'],
                                ],
                            ],
                            'feature_limits' => [
                                'type' => 'object',
                                'required' => ['backup_limit', 'allocation_limit', 'database_limit'],
                                'properties' => [
                                    'backup_limit' => ['type' => 'integer'],
                                    'allocation_limit' => ['type' => ['integer', 'null']],
                                    'database_limit' => ['type' => 'integer'],
                                ],
                            ],
                            'allowed_power_actions' => ['type' => 'array', 'items' => ['type' => 'string']],
                            'docker_image' => ['type' => ['string', 'null']],
                            'permissions' => ['type' => 'array', 'items' => ['type' => 'string']],
                        ],
                    ],
                    'meta' => ['type' => 'object', 'additionalProperties' => true],
                ],
            ],
            'ServerResponse' => [
                'type' => 'object',
                'required' => ['object', 'attributes'],
                'properties' => [
                    'object' => ['type' => 'string', 'const' => 'server'],
                    'attributes' => [
                        'type' => 'object',
                        'required' => ['id', 'name', 'status', 'memory_mib', 'disk_mib', 'cpu_limit'],
                        'properties' => [
                            'id' => ['type' => 'integer'],
                            'name' => ['type' => 'string'],
                            'status' => ['type' => 'string'],
                            'memory_mib' => ['type' => 'integer'],
                            'disk_mib' => ['type' => 'integer'],
                            'cpu_limit' => ['type' => 'integer'],
                        ],
                    ],
                    'meta' => ['type' => 'object', 'additionalProperties' => true],
                ],
            ],
        ];
    }

    /**
     * @return list<array<string, mixed>>
     */
    private function endpointCatalog(): array
    {
        return [
            // Public System
            [
                'method' => 'GET',
                'path' => '/api/v1/health',
                'tag' => 'System',
                'scope' => 'public',
                'operationId' => 'system.health',
                'summary' => 'API health and protocol status',
                'description' => 'Returns current API status and version metadata (detailed versions redacted when API_EXPOSE_VERSION=false).',
                'permission' => null,
                'responseSchemaRef' => 'HealthResponse',
                'responseExample' => ['object' => 'health', 'attributes' => ['status' => 'ok', 'api_version' => 'v1', 'panel_version' => '1.0.0-alpha2', 'protocol_version' => 1]],
            ],
            [
                'method' => 'GET',
                'path' => '/api/v1/openapi.json',
                'tag' => 'System',
                'scope' => 'public',
                'operationId' => 'system.openapi',
                'summary' => 'Download OpenAPI 3.1 specification',
                'description' => 'Returns the full OpenAPI 3.1.0 JSON schema with ETag caching headers.',
                'permission' => null,
                'responseSchemaRef' => 'OpenApiDocument',
            ],

            // Client Permissions & Account
            [
                'method' => 'GET',
                'path' => '/api/v1/client/permissions',
                'tag' => 'Client Account',
                'scope' => 'client',
                'operationId' => 'client.permissions.index',
                'summary' => 'List Client API permissions',
                'description' => 'Returns all Client API permission groups, granular keys, and supported wildcards.',
                'permission' => null,
            ],
            [
                'method' => 'GET',
                'path' => '/api/v1/client/account',
                'tag' => 'Client Account',
                'scope' => 'client',
                'operationId' => 'client.account.show',
                'summary' => 'Get authenticated account details',
                'description' => 'Returns the authenticated user profile and metadata for the active API key.',
                'permission' => 'account.read',
                'responseSchemaRef' => 'UserResponse',
            ],
            [
                'method' => 'PATCH',
                'path' => '/api/v1/client/account',
                'tag' => 'Client Account',
                'scope' => 'client',
                'operationId' => 'client.account.update',
                'summary' => 'Update account name or email',
                'description' => 'Updates name and email. Changing email requires current_password and resets email verification.',
                'permission' => 'account.update',
                'requestExample' => ['name' => 'Alex Rivera', 'email' => 'alex@example.com', 'current_password' => '<current-password>'],
            ],
            [
                'method' => 'PUT',
                'path' => '/api/v1/client/account/password',
                'tag' => 'Client Account',
                'scope' => 'client',
                'operationId' => 'client.account.password.update',
                'summary' => 'Change account password',
                'description' => 'Updates account password after verifying current_password, rotates remember_token, and revokes database web sessions.',
                'permission' => 'account.password',
                'requestExample' => ['current_password' => '<current-password>', 'password' => '<new-strong-password>', 'password_confirmation' => '<new-strong-password>'],
            ],
            [
                'method' => 'GET',
                'path' => '/api/v1/client/account/activity',
                'tag' => 'Client Account',
                'scope' => 'client',
                'operationId' => 'client.account.activity.index',
                'summary' => 'List personal audit activity',
                'description' => 'Returns paginated user activity logs with admin_audit fields redacted.',
                'permission' => 'account.activity.read',
                'paginated' => true,
                'query' => [
                    ['name' => 'method', 'description' => 'Filter by HTTP verb (POST, PATCH, DELETE).'],
                    ['name' => 'search', 'description' => 'Search by action or path.'],
                ],
            ],
            [
                'method' => 'GET',
                'path' => '/api/v1/client/account/sessions',
                'tag' => 'Client Account',
                'scope' => 'client',
                'operationId' => 'client.account.sessions.index',
                'summary' => 'List active web sessions',
                'description' => 'Lists active database-backed web sessions for the user.',
                'permission' => 'account.sessions.read',
                'list' => true,
            ],
            [
                'method' => 'DELETE',
                'path' => '/api/v1/client/account/sessions/{session}',
                'tag' => 'Client Account',
                'scope' => 'client',
                'operationId' => 'client.account.sessions.destroy',
                'summary' => 'Revoke a web session',
                'description' => 'Terminates a database web session and rotates remember_token.',
                'permission' => 'account.sessions.delete',
                'status' => 204,
            ],
            [
                'method' => 'GET',
                'path' => '/api/v1/client/account/api-keys',
                'tag' => 'Client Account',
                'scope' => 'client',
                'operationId' => 'client.account.api_keys.index',
                'summary' => 'List personal Client API keys',
                'description' => 'Returns paginated Client API keys owned by the authenticated user.',
                'permission' => 'account.api_keys.read',
                'paginated' => true,
                'query' => [['name' => 'search', 'description' => 'Filter by name or identifier.']],
            ],
            [
                'method' => 'POST',
                'path' => '/api/v1/client/account/api-keys',
                'tag' => 'Client Account',
                'scope' => 'client',
                'operationId' => 'client.account.api_keys.store',
                'summary' => 'Create a Client API key',
                'description' => 'Issues a scoped Client API key. Cannot grant permissions or server scopes exceeding the authenticating API key.',
                'permission' => 'account.api_keys.create',
                'status' => 201,
                'requestExample' => ['name' => 'CI Backup Runner', 'permissions' => ['server.read', 'backup.read', 'backup.create'], 'allowed_ips' => ['203.0.113.0/24'], 'allowed_servers' => [1, 2]],
            ],
            [
                'method' => 'GET',
                'path' => '/api/v1/client/account/api-keys/{apiKey}',
                'tag' => 'Client Account',
                'scope' => 'client',
                'operationId' => 'client.account.api_keys.show',
                'summary' => 'Get a Client API key',
                'description' => 'Returns metadata for an owned Client API key (token secret is never exposed after creation).',
                'permission' => 'account.api_keys.read',
            ],
            [
                'method' => 'PATCH',
                'path' => '/api/v1/client/account/api-keys/{apiKey}',
                'tag' => 'Client Account',
                'scope' => 'client',
                'operationId' => 'client.account.api_keys.update',
                'summary' => 'Update a Client API key',
                'description' => 'Updates name, permissions, allowed IPs, server scope, rate limit, or revocation status without privilege escalation.',
                'permission' => 'account.api_keys.update',
                'requestExample' => ['name' => 'CI Backup Runner v2', 'revoked' => false],
            ],
            [
                'method' => 'DELETE',
                'path' => '/api/v1/client/account/api-keys/{apiKey}',
                'tag' => 'Client Account',
                'scope' => 'client',
                'operationId' => 'client.account.api_keys.destroy',
                'summary' => 'Delete a Client API key',
                'description' => 'Deletes the Client API key and immediately evicts its authentication cache.',
                'permission' => 'account.api_keys.delete',
                'status' => 204,
            ],

            // Client Servers
            [
                'method' => 'GET',
                'path' => '/api/v1/client/servers',
                'tag' => 'Client Servers',
                'scope' => 'client',
                'operationId' => 'client.servers.index',
                'summary' => 'List accessible servers',
                'description' => 'Lists servers accessible to the user and permitted by the API key server scope.',
                'permission' => 'server.read',
                'paginated' => true,
                'query' => [
                    ['name' => 'scope', 'description' => 'Set to "all" for admins to view all panel servers.'],
                    ['name' => 'status', 'description' => 'Filter by server status (running, offline, installing).'],
                    ['name' => 'node_id', 'type' => 'integer', 'description' => 'Filter by node ID.'],
                    ['name' => 'search', 'description' => 'Search by server name.'],
                    ['name' => 'include', 'description' => 'Comma-separated relations: node,cargo,allocation,allocations.'],
                ],
            ],
            [
                'method' => 'GET',
                'path' => '/api/v1/client/servers/{server}',
                'tag' => 'Client Servers',
                'scope' => 'client',
                'operationId' => 'client.servers.show',
                'summary' => 'Get server details',
                'description' => 'Returns server metadata, limits, allowed power actions, and intersected effective permissions.',
                'permission' => 'server.read',
                'responseSchemaRef' => 'ClientServerResponse',
                'query' => [['name' => 'include', 'description' => 'Comma-separated relations: node,cargo,allocation,allocations.']],
            ],
            [
                'method' => 'GET',
                'path' => '/api/v1/client/servers/{server}/websocket',
                'tag' => 'Client Servers',
                'scope' => 'client',
                'operationId' => 'client.servers.websocket',
                'summary' => 'Issue daemon WebSocket credentials',
                'description' => 'Issues a short-lived HMAC-signed WebSocket token for console logs, commands, and live stats with intersected permissions.',
                'permission' => 'control.console',
            ],
            [
                'method' => 'POST',
                'path' => '/api/v1/client/servers/{server}/power',
                'tag' => 'Client Servers',
                'scope' => 'client',
                'operationId' => 'client.servers.power',
                'summary' => 'Send power signal',
                'description' => 'Dispatches start, stop, restart, kill, or reinstall to skyportd. Signal "reinstall" requires server ownership or administrator status in addition to control.reinstall.',
                'permission' => 'control.start|control.stop|control.restart|control.kill|control.reinstall',
                'requestSchema' => [
                    'type' => 'object',
                    'required' => ['signal'],
                    'properties' => [
                        'signal' => ['type' => 'string', 'enum' => ['start', 'stop', 'restart', 'kill', 'reinstall']],
                    ],
                ],
                'requestExample' => ['signal' => 'restart'],
            ],

            // Client Files
            [
                'method' => 'GET',
                'path' => '/api/v1/client/servers/{server}/files/list',
                'tag' => 'Client Files',
                'scope' => 'client',
                'operationId' => 'client.servers.files.list',
                'summary' => 'List directory entries',
                'description' => 'Lists files and subdirectories at the given relative path.',
                'permission' => 'file.read',
                'query' => [['name' => 'path', 'description' => 'Relative directory path inside the server volume.']],
            ],
            [
                'method' => 'GET',
                'path' => '/api/v1/client/servers/{server}/files/contents',
                'tag' => 'Client Files',
                'scope' => 'client',
                'operationId' => 'client.servers.files.contents',
                'summary' => 'Read file contents',
                'description' => 'Reads UTF-8 text file contents from the server volume.',
                'permission' => 'file.read',
                'query' => [['name' => 'path', 'required' => true, 'description' => 'Relative file path.']],
            ],
            [
                'method' => 'PUT',
                'path' => '/api/v1/client/servers/{server}/files/contents',
                'tag' => 'Client Files',
                'scope' => 'client',
                'operationId' => 'client.servers.files.contents.update',
                'summary' => 'Write file contents',
                'description' => 'Writes or overwrites a text file in the server volume.',
                'permission' => 'file.update',
                'requestExample' => ['path' => 'server.properties', 'contents' => "motd=Skyport Server\n"],
            ],
            [
                'method' => 'POST',
                'path' => '/api/v1/client/servers/{server}/files/create-file',
                'tag' => 'Client Files',
                'scope' => 'client',
                'operationId' => 'client.servers.files.store',
                'summary' => 'Create an empty file',
                'description' => 'Creates a new empty file in the specified directory.',
                'permission' => 'file.create',
                'status' => 201,
                'requestExample' => ['path' => 'config', 'name' => 'settings.yml'],
            ],
            [
                'method' => 'POST',
                'path' => '/api/v1/client/servers/{server}/files/create-folder',
                'tag' => 'Client Files',
                'scope' => 'client',
                'operationId' => 'client.servers.files.directories.store',
                'summary' => 'Create a directory',
                'description' => 'Creates a directory inside the server volume.',
                'permission' => 'file.create',
                'status' => 201,
                'requestExample' => ['path' => '', 'name' => 'plugins'],
            ],
            [
                'method' => 'DELETE',
                'path' => '/api/v1/client/servers/{server}/files/delete',
                'tag' => 'Client Files',
                'scope' => 'client',
                'operationId' => 'client.servers.files.destroy',
                'summary' => 'Delete files or directories',
                'description' => 'Permanently deletes one or more paths inside the server volume.',
                'permission' => 'file.delete',
                'requestExample' => ['paths' => ['logs/latest.log']],
            ],
            [
                'method' => 'PATCH',
                'path' => '/api/v1/client/servers/{server}/files/rename',
                'tag' => 'Client Files',
                'scope' => 'client',
                'operationId' => 'client.servers.files.rename',
                'summary' => 'Rename file or directory',
                'description' => 'Renames a single file or directory.',
                'permission' => 'file.update',
                'requestExample' => ['path' => 'old.txt', 'name' => 'new.txt'],
            ],
            [
                'method' => 'POST',
                'path' => '/api/v1/client/servers/{server}/files/move',
                'tag' => 'Client Files',
                'scope' => 'client',
                'operationId' => 'client.servers.files.move',
                'summary' => 'Move files',
                'description' => 'Moves one or more paths to a target destination directory.',
                'permission' => 'file.update',
                'requestExample' => ['paths' => ['world.bak'], 'destination' => 'archives'],
            ],
            [
                'method' => 'POST',
                'path' => '/api/v1/client/servers/{server}/files/copy',
                'tag' => 'Client Files',
                'scope' => 'client',
                'operationId' => 'client.servers.files.copy',
                'summary' => 'Copy files',
                'description' => 'Copies one or more paths to a target destination directory.',
                'permission' => 'file.create',
                'requestExample' => ['paths' => ['server.properties'], 'destination' => 'backups'],
            ],
            [
                'method' => 'PATCH',
                'path' => '/api/v1/client/servers/{server}/files/permissions',
                'tag' => 'Client Files',
                'scope' => 'client',
                'operationId' => 'client.servers.files.permissions.update',
                'summary' => 'Change file permissions',
                'description' => 'Updates octal POSIX mode bits on selected files.',
                'permission' => 'file.update',
                'requestExample' => ['paths' => ['start.sh'], 'permissions' => '0755'],
            ],
            [
                'method' => 'POST',
                'path' => '/api/v1/client/servers/{server}/files/archive',
                'tag' => 'Client Files',
                'scope' => 'client',
                'operationId' => 'client.servers.files.archive',
                'summary' => 'Archive files into zip',
                'description' => 'Compresses selected files into a zip archive.',
                'permission' => 'file.create',
                'requestExample' => ['paths' => ['world'], 'path' => '', 'name' => 'world-archive.zip'],
            ],
            [
                'method' => 'POST',
                'path' => '/api/v1/client/servers/{server}/files/extract',
                'tag' => 'Client Files',
                'scope' => 'client',
                'operationId' => 'client.servers.files.extract',
                'summary' => 'Extract archive',
                'description' => 'Extracts a zip archive into the destination directory.',
                'permission' => 'file.create',
                'requestExample' => ['path' => 'world-archive.zip', 'destination' => ''],
            ],
            [
                'method' => 'POST',
                'path' => '/api/v1/client/servers/{server}/files/upload',
                'tag' => 'Client Files',
                'scope' => 'client',
                'operationId' => 'client.servers.files.upload',
                'summary' => 'Upload a file',
                'description' => 'Uploads a file (multipart/form-data) to the server volume.',
                'permission' => 'file.create',
                'status' => 201,
                'contentType' => 'multipart/form-data',
                'requestExample' => ['path' => 'plugins', 'file' => '<binary>'],
            ],

            // Client Backups
            [
                'method' => 'GET',
                'path' => '/api/v1/client/servers/{server}/backups',
                'tag' => 'Client Backups',
                'scope' => 'client',
                'operationId' => 'client.servers.backups.index',
                'summary' => 'List server backups',
                'description' => 'Lists backups for the server along with quota metadata.',
                'permission' => 'backup.read',
                'paginated' => true,
                'query' => [['name' => 'status', 'description' => 'Filter by status (creating, completed, restoring, failed).']],
            ],
            [
                'method' => 'POST',
                'path' => '/api/v1/client/servers/{server}/backups',
                'tag' => 'Client Backups',
                'scope' => 'client',
                'operationId' => 'client.servers.backups.store',
                'summary' => 'Create a server backup',
                'description' => 'Reserves backup quota transactionally and dispatches snapshot creation to skyportd.',
                'permission' => 'backup.create',
                'status' => 201,
                'requestExample' => ['name' => 'Pre-update snapshot'],
            ],
            [
                'method' => 'GET',
                'path' => '/api/v1/client/servers/{server}/backups/{backup}',
                'tag' => 'Client Backups',
                'scope' => 'client',
                'operationId' => 'client.servers.backups.show',
                'summary' => 'Get backup details',
                'description' => 'Returns details and status of a server backup.',
                'permission' => 'backup.read',
            ],
            [
                'method' => 'GET',
                'path' => '/api/v1/client/servers/{server}/backups/{backup}/download',
                'tag' => 'Client Backups',
                'scope' => 'client',
                'operationId' => 'client.servers.backups.download',
                'summary' => 'Download backup archive',
                'description' => 'Streams the completed .tar.gz archive from skyportd.',
                'permission' => 'backup.download',
                'binary' => true,
                'binaryMime' => 'application/gzip',
            ],
            [
                'method' => 'POST',
                'path' => '/api/v1/client/servers/{server}/backups/{backup}/restore',
                'tag' => 'Client Backups',
                'scope' => 'client',
                'operationId' => 'client.servers.backups.restore',
                'summary' => 'Restore a backup',
                'description' => 'Marks a completed backup as restoring and triggers daemon restoration.',
                'permission' => 'backup.restore',
            ],
            [
                'method' => 'DELETE',
                'path' => '/api/v1/client/servers/{server}/backups/{backup}',
                'tag' => 'Client Backups',
                'scope' => 'client',
                'operationId' => 'client.servers.backups.destroy',
                'summary' => 'Delete a backup',
                'description' => 'Deletes a backup (protects active creating/restoring backups under 30 minutes).',
                'permission' => 'backup.delete',
                'status' => 204,
            ],

            // Client Databases
            [
                'method' => 'GET',
                'path' => '/api/v1/client/servers/{server}/databases',
                'tag' => 'Client Databases',
                'scope' => 'client',
                'operationId' => 'client.servers.databases.index',
                'summary' => 'List server databases',
                'description' => 'Lists server databases. Passwords are only returned when database.view_password is held by both user and API key.',
                'permission' => 'database.read',
                'paginated' => true,
            ],
            [
                'method' => 'GET',
                'path' => '/api/v1/client/servers/{server}/databases/hosts',
                'tag' => 'Client Databases',
                'scope' => 'client',
                'operationId' => 'client.servers.databases.hosts',
                'summary' => 'List eligible database hosts',
                'description' => 'Lists database hosts available to this server\'s node (never exposes host credentials).',
                'permission' => 'database.read',
                'list' => true,
            ],
            [
                'method' => 'POST',
                'path' => '/api/v1/client/servers/{server}/databases',
                'tag' => 'Client Databases',
                'scope' => 'client',
                'operationId' => 'client.servers.databases.store',
                'summary' => 'Create a server database',
                'description' => 'Provisions a MySQL/MariaDB database and user within database_limit and host capacity.',
                'permission' => 'database.create',
                'status' => 201,
                'requestExample' => ['database_host_id' => 1, 'database' => 'playerdata', 'remote' => '%'],
            ],
            [
                'method' => 'POST',
                'path' => '/api/v1/client/servers/{server}/databases/{database}/rotate-password',
                'tag' => 'Client Databases',
                'scope' => 'client',
                'operationId' => 'client.servers.databases.rotate-password',
                'summary' => 'Rotate database password',
                'description' => 'Generates a new credential on the database host and persists the encrypted secret.',
                'permission' => 'database.update',
            ],
            [
                'method' => 'DELETE',
                'path' => '/api/v1/client/servers/{server}/databases/{database}',
                'tag' => 'Client Databases',
                'scope' => 'client',
                'operationId' => 'client.servers.databases.destroy',
                'summary' => 'Delete a server database',
                'description' => 'Drops the remote database/user and removes the database record.',
                'permission' => 'database.delete',
                'status' => 204,
            ],

            // Client Networking
            [
                'method' => 'GET',
                'path' => '/api/v1/client/servers/{server}/networking/allocations',
                'tag' => 'Client Networking',
                'scope' => 'client',
                'operationId' => 'client.servers.allocations.index',
                'summary' => 'List server allocations',
                'description' => 'Lists IP/port allocations assigned to the server.',
                'permission' => 'allocation.read',
                'list' => true,
            ],
            [
                'method' => 'POST',
                'path' => '/api/v1/client/servers/{server}/networking/allocations',
                'tag' => 'Client Networking',
                'scope' => 'client',
                'operationId' => 'client.servers.allocations.store',
                'summary' => 'Claim extra allocation',
                'description' => 'Claims a random available allocation on the server node within allocation_limit.',
                'permission' => 'allocation.create',
                'status' => 201,
            ],
            [
                'method' => 'PATCH',
                'path' => '/api/v1/client/servers/{server}/networking/allocations/primary',
                'tag' => 'Client Networking',
                'scope' => 'client',
                'operationId' => 'client.servers.allocations.primary.update',
                'summary' => 'Set primary allocation',
                'description' => 'Updates the primary connection allocation and syncs configuration with skyportd.',
                'permission' => 'allocation.update',
                'requestExample' => ['allocation_id' => 12],
            ],
            [
                'method' => 'DELETE',
                'path' => '/api/v1/client/servers/{server}/networking/allocations/{allocation}',
                'tag' => 'Client Networking',
                'scope' => 'client',
                'operationId' => 'client.servers.allocations.destroy',
                'summary' => 'Release extra allocation',
                'description' => 'Releases a non-primary allocation back to the node pool.',
                'permission' => 'allocation.delete',
                'status' => 204,
            ],
            [
                'method' => 'GET',
                'path' => '/api/v1/client/servers/{server}/networking/firewall',
                'tag' => 'Client Networking',
                'scope' => 'client',
                'operationId' => 'client.servers.firewall.index',
                'summary' => 'List firewall rules',
                'description' => 'Lists inbound and outbound firewall rules configured for the server.',
                'permission' => 'firewall.read',
                'paginated' => true,
            ],
            [
                'method' => 'POST',
                'path' => '/api/v1/client/servers/{server}/networking/firewall',
                'tag' => 'Client Networking',
                'scope' => 'client',
                'operationId' => 'client.servers.firewall.store',
                'summary' => 'Create a firewall rule',
                'description' => 'Adds an inbound or outbound TCP, UDP, or ICMP firewall rule.',
                'permission' => 'firewall.create',
                'status' => 201,
                'requestExample' => ['direction' => 'inbound', 'action' => 'allow', 'protocol' => 'tcp', 'source' => '0.0.0.0/0', 'port_start' => 25565, 'port_end' => 25565, 'notes' => 'Minecraft port'],
            ],
            [
                'method' => 'DELETE',
                'path' => '/api/v1/client/servers/{server}/networking/firewall/{rule}',
                'tag' => 'Client Networking',
                'scope' => 'client',
                'operationId' => 'client.servers.firewall.destroy',
                'summary' => 'Delete a firewall rule',
                'description' => 'Deletes a firewall rule belonging to the server.',
                'permission' => 'firewall.delete',
                'status' => 204,
            ],
            [
                'method' => 'GET',
                'path' => '/api/v1/client/servers/{server}/networking/interconnect',
                'tag' => 'Client Networking',
                'scope' => 'client',
                'operationId' => 'client.servers.interconnect.index',
                'summary' => 'List private interconnects',
                'description' => 'Lists node-scoped private networks owned by the server owner.',
                'permission' => 'interconnect.read|settings.read',
                'list' => true,
            ],
            [
                'method' => 'POST',
                'path' => '/api/v1/client/servers/{server}/networking/interconnect',
                'tag' => 'Client Networking',
                'scope' => 'client',
                'operationId' => 'client.servers.interconnect.store',
                'summary' => 'Create an interconnect',
                'description' => 'Creates a node-scoped private interconnect and attaches the server (owner/admin only).',
                'permission' => 'interconnect.create',
                'status' => 201,
                'requestExample' => ['name' => 'backend-mesh'],
            ],
            [
                'method' => 'POST',
                'path' => '/api/v1/client/servers/{server}/networking/interconnect/{interconnect}/join',
                'tag' => 'Client Networking',
                'scope' => 'client',
                'operationId' => 'client.servers.interconnect.join',
                'summary' => 'Join an interconnect',
                'description' => 'Attaches this server to an existing interconnect on the same node.',
                'permission' => 'interconnect.update',
            ],
            [
                'method' => 'POST',
                'path' => '/api/v1/client/servers/{server}/networking/interconnect/{interconnect}/leave',
                'tag' => 'Client Networking',
                'scope' => 'client',
                'operationId' => 'client.servers.interconnect.leave',
                'summary' => 'Leave an interconnect',
                'description' => 'Detaches this server and prunes the interconnect if empty.',
                'permission' => 'interconnect.update',
            ],
            [
                'method' => 'POST',
                'path' => '/api/v1/client/servers/{server}/networking/interconnect/{interconnect}/add-server',
                'tag' => 'Client Networking',
                'scope' => 'client',
                'operationId' => 'client.servers.interconnect.add-server',
                'summary' => 'Add another server to interconnect',
                'description' => 'Attaches another owned server on the same node to the interconnect.',
                'permission' => 'interconnect.update',
                'requestExample' => ['server_id' => 4],
            ],
            [
                'method' => 'POST',
                'path' => '/api/v1/client/servers/{server}/networking/interconnect/{interconnect}/remove-server',
                'tag' => 'Client Networking',
                'scope' => 'client',
                'operationId' => 'client.servers.interconnect.remove-server',
                'summary' => 'Remove server from interconnect',
                'description' => 'Detaches a specified owned server and prunes the interconnect if empty.',
                'permission' => 'interconnect.update',
                'requestExample' => ['server_id' => 4],
            ],
            [
                'method' => 'DELETE',
                'path' => '/api/v1/client/servers/{server}/networking/interconnect/{interconnect}',
                'tag' => 'Client Networking',
                'scope' => 'client',
                'operationId' => 'client.servers.interconnect.destroy',
                'summary' => 'Delete an interconnect',
                'description' => 'Deletes a node-scoped private interconnect.',
                'permission' => 'interconnect.delete',
                'status' => 204,
            ],

            // Client Workflows
            [
                'method' => 'GET',
                'path' => '/api/v1/client/servers/{server}/workflows',
                'tag' => 'Client Workflows',
                'scope' => 'client',
                'operationId' => 'client.servers.workflows.index',
                'summary' => 'List server workflows',
                'description' => 'Lists automation workflows for the server (owner/admin only).',
                'permission' => 'workflow.read',
                'paginated' => true,
            ],
            [
                'method' => 'POST',
                'path' => '/api/v1/client/servers/{server}/workflows',
                'tag' => 'Client Workflows',
                'scope' => 'client',
                'operationId' => 'client.servers.workflows.store',
                'summary' => 'Create a workflow',
                'description' => 'Creates a new automation workflow on the server.',
                'permission' => 'workflow.create',
                'status' => 201,
                'requestExample' => ['name' => 'Daily Restart & Backup'],
            ],
            [
                'method' => 'GET',
                'path' => '/api/v1/client/servers/{server}/workflows/{workflow}',
                'tag' => 'Client Workflows',
                'scope' => 'client',
                'operationId' => 'client.servers.workflows.show',
                'summary' => 'Get a workflow',
                'description' => 'Returns workflow nodes, edges, and enabled flag.',
                'permission' => 'workflow.read',
            ],
            [
                'method' => 'PATCH',
                'path' => '/api/v1/client/servers/{server}/workflows/{workflow}',
                'tag' => 'Client Workflows',
                'scope' => 'client',
                'operationId' => 'client.servers.workflows.update',
                'summary' => 'Update a workflow',
                'description' => 'Updates workflow name, enabled status, nodes, and edges.',
                'permission' => 'workflow.update',
                'requestExample' => ['enabled' => true, 'nodes' => [['id' => 'n1', 'type' => 'trigger', 'kind' => 'schedule', 'config' => ['cron' => '0 4 * * *']]], 'edges' => []],
            ],
            [
                'method' => 'DELETE',
                'path' => '/api/v1/client/servers/{server}/workflows/{workflow}',
                'tag' => 'Client Workflows',
                'scope' => 'client',
                'operationId' => 'client.servers.workflows.destroy',
                'summary' => 'Delete a workflow',
                'description' => 'Deletes a workflow belonging to the server.',
                'permission' => 'workflow.delete',
                'status' => 204,
            ],

            // Client Subusers
            [
                'method' => 'GET',
                'path' => '/api/v1/client/servers/{server}/users',
                'tag' => 'Client Subusers',
                'scope' => 'client',
                'operationId' => 'client.servers.users.index',
                'summary' => 'List server subusers',
                'description' => 'Lists subuser emails and canonical permissions without exposing account registration state.',
                'permission' => 'user.read',
                'paginated' => true,
            ],
            [
                'method' => 'POST',
                'path' => '/api/v1/client/servers/{server}/users',
                'tag' => 'Client Subusers',
                'scope' => 'client',
                'operationId' => 'client.servers.users.store',
                'summary' => 'Add a server subuser',
                'description' => 'Adds a non-enumerating subuser invitation with granular permissions (owner/admin only).',
                'permission' => 'user.create',
                'status' => 201,
                'requestExample' => ['email' => 'operator@example.com', 'permissions' => ['control.console', 'file.read']],
            ],
            [
                'method' => 'PATCH',
                'path' => '/api/v1/client/servers/{server}/users/{serverUser}',
                'tag' => 'Client Subusers',
                'scope' => 'client',
                'operationId' => 'client.servers.users.update',
                'summary' => 'Update subuser permissions',
                'description' => 'Replaces granular permissions for an existing subuser (owner/admin only).',
                'permission' => 'user.update',
                'requestExample' => ['permissions' => ['control.console', 'control.restart', 'file.read']],
            ],
            [
                'method' => 'DELETE',
                'path' => '/api/v1/client/servers/{server}/users/{serverUser}',
                'tag' => 'Client Subusers',
                'scope' => 'client',
                'operationId' => 'client.servers.users.destroy',
                'summary' => 'Remove a subuser',
                'description' => 'Revokes a subuser from the server (owner/admin only).',
                'permission' => 'user.delete',
                'status' => 204,
            ],

            // Client Server Settings
            [
                'method' => 'GET',
                'path' => '/api/v1/client/servers/{server}/settings',
                'tag' => 'Client Settings',
                'scope' => 'client',
                'operationId' => 'client.servers.settings.show',
                'summary' => 'Get server settings & SFTP info',
                'description' => 'Returns server name, startup command, available Cargo Docker images, and SFTP host/port.',
                'permission' => 'settings.read',
            ],
            [
                'method' => 'PATCH',
                'path' => '/api/v1/client/servers/{server}/settings/general',
                'tag' => 'Client Settings',
                'scope' => 'client',
                'operationId' => 'client.servers.settings.general.update',
                'summary' => 'Rename server',
                'description' => 'Updates the display name and syncs state to skyportd.',
                'permission' => 'settings.rename',
                'requestExample' => ['name' => 'Survival SMP'],
            ],
            [
                'method' => 'PATCH',
                'path' => '/api/v1/client/servers/{server}/settings/startup',
                'tag' => 'Client Settings',
                'scope' => 'client',
                'operationId' => 'client.servers.settings.startup.update',
                'summary' => 'Update server Docker image',
                'description' => 'Selects an allowed Docker image from the server Cargo and syncs to skyportd.',
                'permission' => 'settings.startup',
                'requestExample' => ['docker_image' => 'ghcr.io/skyportsh/java:21'],
            ],

            // Application Overview & Permissions
            [
                'method' => 'GET',
                'path' => '/api/v1/application/overview',
                'tag' => 'Application Overview',
                'scope' => 'application',
                'operationId' => 'application.overview',
                'summary' => 'Get system-wide overview',
                'description' => 'Returns global counts, allocated memory/disk, node summaries, and panel/protocol version info.',
                'permission' => 'admin.overview.read',
            ],
            [
                'method' => 'GET',
                'path' => '/api/v1/application/permissions',
                'tag' => 'Application Overview',
                'scope' => 'application',
                'operationId' => 'application.permissions.index',
                'summary' => 'List all Application & Client permissions',
                'description' => 'Returns complete permission catalogs for Application and Client API keys.',
                'permission' => null,
            ],

            // Application Users
            [
                'method' => 'GET',
                'path' => '/api/v1/application/users',
                'tag' => 'Application Users',
                'scope' => 'application',
                'operationId' => 'application.users.index',
                'summary' => 'List all users',
                'description' => 'Returns paginated panel users with search, admin_only, and suspended filters.',
                'permission' => 'admin.users.read',
                'paginated' => true,
                'query' => [
                    ['name' => 'search', 'description' => 'Filter by name or email.'],
                    ['name' => 'admin_only', 'type' => 'boolean', 'description' => 'Only return admin users.'],
                    ['name' => 'suspended', 'type' => 'boolean', 'description' => 'Only return suspended users.'],
                ],
            ],
            [
                'method' => 'POST',
                'path' => '/api/v1/application/users',
                'tag' => 'Application Users',
                'scope' => 'application',
                'operationId' => 'application.users.store',
                'summary' => 'Create a user',
                'description' => 'Provisions a new user account. Setting is_admin=true additionally requires root.manage_admins.',
                'permission' => 'admin.users.create',
                'status' => 201,
                'responseSchemaRef' => 'UserResponse',
                'requestExample' => ['name' => 'Jane Doe', 'email' => 'jane@example.com', 'password' => '<user-password>', 'is_admin' => false],
            ],
            [
                'method' => 'GET',
                'path' => '/api/v1/application/users/{user}',
                'tag' => 'Application Users',
                'scope' => 'application',
                'operationId' => 'application.users.show',
                'summary' => 'Get a user',
                'description' => 'Returns user profile details and owned server count.',
                'permission' => 'admin.users.read',
                'responseSchemaRef' => 'UserResponse',
            ],
            [
                'method' => 'PATCH',
                'path' => '/api/v1/application/users/{user}',
                'tag' => 'Application Users',
                'scope' => 'application',
                'operationId' => 'application.users.update',
                'summary' => 'Update a user',
                'description' => 'Updates user profile, email, password, or admin flag and flushes cached API keys. Modifying an existing admin or changing is_admin requires root.manage_admins; resetting password or changing email requires root.manage_passwords and rotates sessions.',
                'permission' => 'admin.users.update',
                'responseSchemaRef' => 'UserResponse',
                'requestExample' => ['name' => 'Jane Updated', 'is_admin' => false],
            ],
            [
                'method' => 'POST',
                'path' => '/api/v1/application/users/{user}/suspend',
                'tag' => 'Application Users',
                'scope' => 'application',
                'operationId' => 'application.users.suspend',
                'summary' => 'Suspend a user',
                'description' => 'Suspends the user and immediately invalidates all active API keys. Suspending an administrator requires root.manage_admins.',
                'permission' => 'admin.users.suspend',
            ],
            [
                'method' => 'POST',
                'path' => '/api/v1/application/users/{user}/unsuspend',
                'tag' => 'Application Users',
                'scope' => 'application',
                'operationId' => 'application.users.unsuspend',
                'summary' => 'Unsuspend a user',
                'description' => 'Lifts suspension on the user account. Unsuspending an administrator requires root.manage_admins.',
                'permission' => 'admin.users.suspend',
            ],
            [
                'method' => 'DELETE',
                'path' => '/api/v1/application/users/{user}',
                'tag' => 'Application Users',
                'scope' => 'application',
                'operationId' => 'application.users.destroy',
                'summary' => 'Delete a user',
                'description' => 'Safely cleans up owned servers on skyportd, drops remote databases, releases allocations, evicts API keys, and deletes the user. Deleting an administrator requires root.manage_admins.',
                'permission' => 'admin.users.delete',
                'status' => 204,
            ],
            [
                'method' => 'DELETE',
                'path' => '/api/v1/application/users/bulk',
                'tag' => 'Application Users',
                'scope' => 'application',
                'operationId' => 'application.users.bulk-destroy',
                'summary' => 'Bulk delete users',
                'description' => 'Safely deletes up to 100 users in deterministic lock order (never deleting the caller).',
                'permission' => 'admin.users.delete',
                'requestExample' => ['ids' => [12, 13]],
            ],

            // Application Locations
            [
                'method' => 'GET',
                'path' => '/api/v1/application/locations',
                'tag' => 'Application Locations',
                'scope' => 'application',
                'operationId' => 'application.locations.index',
                'summary' => 'List locations',
                'description' => 'Lists geographic locations with attached node counts.',
                'permission' => 'admin.locations.read',
                'paginated' => true,
                'query' => [['name' => 'search', 'description' => 'Filter by name or country.']],
            ],
            [
                'method' => 'POST',
                'path' => '/api/v1/application/locations',
                'tag' => 'Application Locations',
                'scope' => 'application',
                'operationId' => 'application.locations.store',
                'summary' => 'Create a location',
                'description' => 'Creates a datacenter location.',
                'permission' => 'admin.locations.create',
                'status' => 201,
                'requestExample' => ['name' => 'Paris DC1', 'country' => 'FR'],
            ],
            [
                'method' => 'GET',
                'path' => '/api/v1/application/locations/{location}',
                'tag' => 'Application Locations',
                'scope' => 'application',
                'operationId' => 'application.locations.show',
                'summary' => 'Get a location',
                'description' => 'Returns details for a location.',
                'permission' => 'admin.locations.read',
            ],
            [
                'method' => 'PATCH',
                'path' => '/api/v1/application/locations/{location}',
                'tag' => 'Application Locations',
                'scope' => 'application',
                'operationId' => 'application.locations.update',
                'summary' => 'Update a location',
                'description' => 'Updates location name or country.',
                'permission' => 'admin.locations.update',
                'requestExample' => ['name' => 'Paris DC2', 'country' => 'FR'],
            ],
            [
                'method' => 'DELETE',
                'path' => '/api/v1/application/locations/{location}',
                'tag' => 'Application Locations',
                'scope' => 'application',
                'operationId' => 'application.locations.destroy',
                'summary' => 'Delete a location',
                'description' => 'Deletes a location.',
                'permission' => 'admin.locations.delete',
                'status' => 204,
            ],
            [
                'method' => 'DELETE',
                'path' => '/api/v1/application/locations/bulk',
                'tag' => 'Application Locations',
                'scope' => 'application',
                'operationId' => 'application.locations.bulk-destroy',
                'summary' => 'Bulk delete locations',
                'description' => 'Deletes up to 100 locations.',
                'permission' => 'admin.locations.delete',
                'requestExample' => ['ids' => [3, 4]],
            ],

            // Application Nodes & Allocations
            [
                'method' => 'GET',
                'path' => '/api/v1/application/nodes',
                'tag' => 'Application Nodes',
                'scope' => 'application',
                'operationId' => 'application.nodes.index',
                'summary' => 'List nodes',
                'description' => 'Lists nodes with server/allocation counts. Use ?include=location,allocations to embed relations.',
                'permission' => 'admin.nodes.read',
                'paginated' => true,
                'query' => [
                    ['name' => 'location_id', 'type' => 'integer', 'description' => 'Filter by location ID.'],
                    ['name' => 'status', 'description' => 'Filter by status (online, configured, draft).'],
                    ['name' => 'search', 'description' => 'Search by name or FQDN.'],
                    ['name' => 'include', 'description' => 'Comma-separated relations: location,allocations.'],
                ],
            ],
            [
                'method' => 'POST',
                'path' => '/api/v1/application/nodes',
                'tag' => 'Application Nodes',
                'scope' => 'application',
                'operationId' => 'application.nodes.store',
                'summary' => 'Create a node',
                'description' => 'Creates a node validating ValidNodeFqdn to block SSRF targets.',
                'permission' => 'admin.nodes.create',
                'status' => 201,
                'requestExample' => ['name' => 'eu-west-01', 'location_id' => 1, 'fqdn' => 'eu1.nodes.example.com', 'daemon_port' => 2800, 'sftp_port' => 3128, 'use_ssl' => true],
            ],
            [
                'method' => 'GET',
                'path' => '/api/v1/application/nodes/{node}',
                'tag' => 'Application Nodes',
                'scope' => 'application',
                'operationId' => 'application.nodes.show',
                'summary' => 'Get a node',
                'description' => 'Returns node configuration, status, and resource counts.',
                'permission' => 'admin.nodes.read',
                'query' => [['name' => 'include', 'description' => 'Optional: location,allocations.']],
            ],
            [
                'method' => 'PATCH',
                'path' => '/api/v1/application/nodes/{node}',
                'tag' => 'Application Nodes',
                'scope' => 'application',
                'operationId' => 'application.nodes.update',
                'summary' => 'Update a node',
                'description' => 'Updates node settings and pushes configuration sync to skyportd.',
                'permission' => 'admin.nodes.update',
                'requestExample' => ['name' => 'eu-west-01', 'location_id' => 1, 'fqdn' => 'eu1.nodes.example.com', 'daemon_port' => 2800, 'sftp_port' => 3128, 'use_ssl' => true],
            ],
            [
                'method' => 'DELETE',
                'path' => '/api/v1/application/nodes/{node}',
                'tag' => 'Application Nodes',
                'scope' => 'application',
                'operationId' => 'application.nodes.destroy',
                'summary' => 'Delete a node',
                'description' => 'Deletes a node.',
                'permission' => 'admin.nodes.delete',
                'status' => 204,
            ],
            [
                'method' => 'DELETE',
                'path' => '/api/v1/application/nodes/bulk',
                'tag' => 'Application Nodes',
                'scope' => 'application',
                'operationId' => 'application.nodes.bulk-destroy',
                'summary' => 'Bulk delete nodes',
                'description' => 'Deletes up to 100 nodes.',
                'permission' => 'admin.nodes.delete',
                'requestExample' => ['ids' => [2, 3]],
            ],
            [
                'method' => 'POST',
                'path' => '/api/v1/application/nodes/{node}/configuration-token',
                'tag' => 'Application Nodes',
                'scope' => 'application',
                'operationId' => 'application.nodes.configure-token',
                'summary' => 'Issue node enrollment token',
                'description' => 'Generates a one-time 1-hour enrollment token for skyportd.',
                'permission' => 'admin.nodes.configure',
                'status' => 201,
            ],
            [
                'method' => 'GET',
                'path' => '/api/v1/application/nodes/{node}/allocations',
                'tag' => 'Application Nodes',
                'scope' => 'application',
                'operationId' => 'application.nodes.allocations.index',
                'summary' => 'List node allocations',
                'description' => 'Lists IP/port allocations on a node with pagination and assignment filter.',
                'permission' => 'admin.allocations.read',
                'paginated' => true,
                'query' => [['name' => 'assigned', 'type' => 'boolean', 'description' => 'Filter assigned vs unassigned ports.']],
            ],
            [
                'method' => 'POST',
                'path' => '/api/v1/application/nodes/{node}/allocations',
                'tag' => 'Application Nodes',
                'scope' => 'application',
                'operationId' => 'application.nodes.allocations.store',
                'summary' => 'Create node allocations',
                'description' => 'Creates either a single port or a bounded inclusive port range (max 1000 ports per request) using a valid IPv4/IPv6 bind_ip.',
                'permission' => 'admin.allocations.create',
                'status' => 201,
                'list' => true,
                'requestSchema' => [
                    'type' => 'object',
                    'required' => ['mode', 'bind_ip'],
                    'properties' => [
                        'mode' => ['type' => 'string', 'enum' => ['single', 'range']],
                        'bind_ip' => ['type' => 'string', 'description' => 'Valid IPv4 or IPv6 bind address.'],
                        'ip_alias' => ['type' => ['string', 'null']],
                        'port' => ['type' => 'integer', 'minimum' => 1, 'maximum' => 65535],
                        'start_port' => ['type' => 'integer', 'minimum' => 1, 'maximum' => 65535],
                        'end_port' => ['type' => 'integer', 'minimum' => 1, 'maximum' => 65535],
                    ],
                ],
                'requestExample' => ['mode' => 'range', 'bind_ip' => '0.0.0.0', 'ip_alias' => 'play.example.com', 'start_port' => 25565, 'end_port' => 25575],
            ],
            [
                'method' => 'DELETE',
                'path' => '/api/v1/application/nodes/{node}/allocations/{allocation}',
                'tag' => 'Application Nodes',
                'scope' => 'application',
                'operationId' => 'application.nodes.allocations.destroy',
                'summary' => 'Delete node allocation',
                'description' => 'Deletes an unassigned allocation from the node.',
                'permission' => 'admin.allocations.delete',
                'status' => 204,
            ],
            [
                'method' => 'DELETE',
                'path' => '/api/v1/application/nodes/{node}/allocations/bulk',
                'tag' => 'Application Nodes',
                'scope' => 'application',
                'operationId' => 'application.nodes.allocations.bulk-destroy',
                'summary' => 'Bulk delete node allocations',
                'description' => 'Deletes up to 100 unassigned allocations from the node.',
                'permission' => 'admin.allocations.delete',
                'requestExample' => ['ids' => [10, 11, 12]],
            ],

            // Application Cargo & Depot
            [
                'method' => 'GET',
                'path' => '/api/v1/application/cargo',
                'tag' => 'Application Cargo & Depot',
                'scope' => 'application',
                'operationId' => 'application.cargo.index',
                'summary' => 'List cargo definitions',
                'description' => 'Lists installed cargo server templates.',
                'permission' => 'admin.cargo.read',
                'paginated' => true,
                'query' => [
                    ['name' => 'search', 'description' => 'Search by name, author, description, or slug.'],
                    ['name' => 'source_type', 'description' => 'Filter by source_type.'],
                    ['name' => 'include_definition', 'type' => 'boolean', 'description' => 'Include full JSON definition/cargofile (default true).'],
                ],
            ],
            [
                'method' => 'POST',
                'path' => '/api/v1/application/cargo',
                'tag' => 'Application Cargo & Depot',
                'scope' => 'application',
                'operationId' => 'application.cargo.store',
                'summary' => 'Create a cargo definition',
                'description' => 'Creates a starter Skyport Cargo definition.',
                'permission' => 'admin.cargo.create',
                'status' => 201,
                'requestExample' => ['name' => 'PaperMC', 'author' => 'ops@example.com', 'description' => 'High-performance Minecraft server'],
            ],
            [
                'method' => 'POST',
                'path' => '/api/v1/application/cargo/import',
                'tag' => 'Application Cargo & Depot',
                'scope' => 'application',
                'operationId' => 'application.cargo.import',
                'summary' => 'Import Cargo or Pterodactyl egg',
                'description' => 'Imports a .cargofile (SPDL_v1) or Pterodactyl egg (PTDL_v1/v2) JSON payload.',
                'permission' => 'admin.cargo.import',
                'status' => 201,
                'requestExample' => ['content' => '{"meta":{"version":"SPDL_v1"},...}'],
            ],
            [
                'method' => 'GET',
                'path' => '/api/v1/application/cargo/{cargo}',
                'tag' => 'Application Cargo & Depot',
                'scope' => 'application',
                'operationId' => 'application.cargo.show',
                'summary' => 'Get a cargo definition',
                'description' => 'Returns full Cargo definition, variables, Docker images, and server count.',
                'permission' => 'admin.cargo.read',
            ],
            [
                'method' => 'PATCH',
                'path' => '/api/v1/application/cargo/{cargo}',
                'tag' => 'Application Cargo & Depot',
                'scope' => 'application',
                'operationId' => 'application.cargo.update',
                'summary' => 'Update a cargo definition',
                'description' => 'Parses and updates the Cargo definition from cargofile text.',
                'permission' => 'admin.cargo.update',
                'requestExample' => ['cargofile' => '...'],
            ],
            [
                'method' => 'DELETE',
                'path' => '/api/v1/application/cargo/{cargo}',
                'tag' => 'Application Cargo & Depot',
                'scope' => 'application',
                'operationId' => 'application.cargo.destroy',
                'summary' => 'Delete a cargo',
                'description' => 'Deletes a cargo definition.',
                'permission' => 'admin.cargo.delete',
                'status' => 204,
            ],
            [
                'method' => 'DELETE',
                'path' => '/api/v1/application/cargo/bulk',
                'tag' => 'Application Cargo & Depot',
                'scope' => 'application',
                'operationId' => 'application.cargo.bulk-destroy',
                'summary' => 'Bulk delete cargos',
                'description' => 'Deletes up to 100 cargo definitions.',
                'permission' => 'admin.cargo.delete',
                'requestExample' => ['ids' => [4, 5]],
            ],
            [
                'method' => 'GET',
                'path' => '/api/v1/application/depot',
                'tag' => 'Application Cargo & Depot',
                'scope' => 'application',
                'operationId' => 'application.depot.index',
                'summary' => 'List Depot catalog',
                'description' => 'Lists curated Depot catalog entries and installation status.',
                'permission' => 'admin.depot.read',
            ],
            [
                'method' => 'POST',
                'path' => '/api/v1/application/depot/{key}/install',
                'tag' => 'Application Cargo & Depot',
                'scope' => 'application',
                'operationId' => 'application.depot.install',
                'summary' => 'Install cargo from Depot',
                'description' => 'Installs a curated Cargo template by Depot key.',
                'permission' => 'admin.depot.install',
                'status' => 201,
            ],
            [
                'method' => 'DELETE',
                'path' => '/api/v1/application/depot/{key}',
                'tag' => 'Application Cargo & Depot',
                'scope' => 'application',
                'operationId' => 'application.depot.destroy',
                'summary' => 'Uninstall Depot cargo',
                'description' => 'Removes an unused Depot-installed cargo.',
                'permission' => 'admin.depot.delete',
                'status' => 204,
            ],

            // Application Servers
            [
                'method' => 'GET',
                'path' => '/api/v1/application/servers',
                'tag' => 'Application Servers',
                'scope' => 'application',
                'operationId' => 'application.servers.index',
                'summary' => 'List all servers',
                'description' => 'Lists all panel servers with filtering, search, selective ?include=, and cursor/offset pagination.',
                'permission' => 'admin.servers.read',
                'paginated' => true,
                'query' => [
                    ['name' => 'user_id', 'type' => 'integer', 'description' => 'Filter by owner user ID.'],
                    ['name' => 'node_id', 'type' => 'integer', 'description' => 'Filter by node ID.'],
                    ['name' => 'cargo_id', 'type' => 'integer', 'description' => 'Filter by cargo ID.'],
                    ['name' => 'status', 'description' => 'Filter by runtime status.'],
                    ['name' => 'search', 'description' => 'Search by name or status.'],
                    ['name' => 'include', 'description' => 'Comma-separated relations: user,node,cargo,allocation,allocations,transfer.'],
                ],
            ],
            [
                'method' => 'POST',
                'path' => '/api/v1/application/servers',
                'tag' => 'Application Servers',
                'scope' => 'application',
                'operationId' => 'application.servers.store',
                'summary' => 'Create a server',
                'description' => 'Atomically reserves allocation, validates node online state, creates the server, and pushes state to skyportd.',
                'permission' => 'admin.servers.create',
                'status' => 201,
                'responseSchemaRef' => 'ServerResponse',
                'requestExample' => ['name' => 'Survival-01', 'user_id' => 2, 'node_id' => 1, 'cargo_id' => 1, 'allocation_id' => 5, 'memory_mib' => 4096, 'cpu_limit' => 200, 'disk_mib' => 20480, 'backup_limit' => 3, 'database_limit' => 2],
            ],
            [
                'method' => 'GET',
                'path' => '/api/v1/application/servers/{server}',
                'tag' => 'Application Servers',
                'scope' => 'application',
                'operationId' => 'application.servers.show',
                'summary' => 'Get server details',
                'description' => 'Returns complete server configuration, owner, node, allocation, transfer, and limits.',
                'permission' => 'admin.servers.read',
                'responseSchemaRef' => 'ServerResponse',
                'query' => [['name' => 'include', 'description' => 'Comma-separated relations: allocations.']],
            ],
            [
                'method' => 'PATCH',
                'path' => '/api/v1/application/servers/{server}',
                'tag' => 'Application Servers',
                'scope' => 'application',
                'operationId' => 'application.servers.update',
                'summary' => 'Update server limits or owner',
                'description' => 'Updates server resources, allocation, or owner (atomically detaching interconnects and revoking subusers on ownership transfer) and pushes to skyportd.',
                'permission' => 'admin.servers.update',
                'responseSchemaRef' => 'ServerResponse',
                'requestExample' => ['name' => 'Survival-01', 'user_id' => 2, 'node_id' => 1, 'cargo_id' => 1, 'allocation_id' => 5, 'memory_mib' => 8192, 'cpu_limit' => 400, 'disk_mib' => 40960],
            ],
            [
                'method' => 'PATCH',
                'path' => '/api/v1/application/servers/{server}/startup',
                'tag' => 'Application Servers',
                'scope' => 'application',
                'operationId' => 'application.servers.update-startup',
                'summary' => 'Update server startup overrides',
                'description' => 'Updates startup command override, Docker image override, and cargo variables.',
                'permission' => 'admin.servers.startup',
                'requestExample' => ['startup_command_override' => 'java -Xms1G -Xmx{{SERVER_MEMORY}}M -jar server.jar', 'variables' => ['SERVER_PORT' => '25565']],
            ],
            [
                'method' => 'GET',
                'path' => '/api/v1/application/servers/{server}/allocations',
                'tag' => 'Application Servers',
                'scope' => 'application',
                'operationId' => 'application.servers.allocations.index',
                'summary' => 'List server allocations',
                'description' => 'Lists primary and extra IP/port allocations assigned to the server.',
                'permission' => 'admin.servers.read',
                'list' => true,
            ],
            [
                'method' => 'POST',
                'path' => '/api/v1/application/servers/{server}/allocations',
                'tag' => 'Application Servers',
                'scope' => 'application',
                'operationId' => 'application.servers.allocations.store',
                'summary' => 'Add port allocation to server',
                'description' => 'Assigns an available IP/port allocation on the server node (by allocation_id, or the next free node allocation if omitted) and syncs with skyportd.',
                'permission' => 'admin.servers.update',
                'status' => 201,
                'requestSchema' => [
                    'type' => 'object',
                    'properties' => [
                        'allocation_id' => ['type' => ['integer', 'null'], 'description' => 'Optional specific unassigned allocation ID on the server node.'],
                    ],
                ],
                'requestExample' => ['allocation_id' => 12],
            ],
            [
                'method' => 'PATCH',
                'path' => '/api/v1/application/servers/{server}/allocations/primary',
                'tag' => 'Application Servers',
                'scope' => 'application',
                'operationId' => 'application.servers.allocations.primary.update',
                'summary' => 'Set server primary allocation',
                'description' => 'Switches the server primary allocation (keeping the previous primary as an extra allocation) and syncs with skyportd.',
                'permission' => 'admin.servers.update',
                'requestSchema' => [
                    'type' => 'object',
                    'required' => ['allocation_id'],
                    'properties' => [
                        'allocation_id' => ['type' => 'integer', 'description' => 'ID of an allocation currently assigned to this server.'],
                    ],
                ],
                'requestExample' => ['allocation_id' => 12],
            ],
            [
                'method' => 'DELETE',
                'path' => '/api/v1/application/servers/{server}/allocations/{allocation}',
                'tag' => 'Application Servers',
                'scope' => 'application',
                'operationId' => 'application.servers.allocations.destroy',
                'summary' => 'Remove extra server allocation',
                'description' => 'Releases a non-primary allocation back to the node pool and syncs with skyportd.',
                'permission' => 'admin.servers.update',
                'status' => 204,
            ],
            [
                'method' => 'POST',
                'path' => '/api/v1/application/servers/{server}/reinstall',
                'tag' => 'Application Servers',
                'scope' => 'application',
                'operationId' => 'application.servers.reinstall',
                'summary' => 'Reinstall a server',
                'description' => 'Dispatches a reinstall signal to skyportd.',
                'permission' => 'admin.servers.reinstall',
            ],
            [
                'method' => 'GET',
                'path' => '/api/v1/application/servers/{server}/install-log',
                'tag' => 'Application Servers',
                'scope' => 'application',
                'operationId' => 'application.servers.install-log',
                'summary' => 'Download server install log',
                'description' => 'Proxies the install log stream safely from skyportd.',
                'permission' => 'admin.servers.install_log',
                'binary' => true,
                'binaryMime' => 'text/plain',
            ],
            [
                'method' => 'POST',
                'path' => '/api/v1/application/servers/{server}/transfer',
                'tag' => 'Application Servers',
                'scope' => 'application',
                'operationId' => 'application.servers.transfer',
                'summary' => 'Initiate server transfer',
                'description' => 'Initiates a cross-node server transfer to target_node_id and target_allocation_id.',
                'permission' => 'admin.servers.transfer',
                'status' => 202,
                'requestExample' => ['target_node_id' => 2, 'target_allocation_id' => 30],
            ],
            [
                'method' => 'POST',
                'path' => '/api/v1/application/servers/{server}/transfer/cancel',
                'tag' => 'Application Servers',
                'scope' => 'application',
                'operationId' => 'application.servers.transfer.cancel',
                'summary' => 'Cancel active transfer',
                'description' => 'Cancels an active cross-node transfer.',
                'permission' => 'admin.servers.transfer',
            ],
            [
                'method' => 'DELETE',
                'path' => '/api/v1/application/servers/{server}',
                'tag' => 'Application Servers',
                'scope' => 'application',
                'operationId' => 'application.servers.destroy',
                'summary' => 'Delete a server',
                'description' => 'Removes server state on skyportd, drops provisioned databases, releases allocations, and deletes the server.',
                'permission' => 'admin.servers.delete',
                'status' => 204,
            ],
            [
                'method' => 'DELETE',
                'path' => '/api/v1/application/servers/bulk',
                'tag' => 'Application Servers',
                'scope' => 'application',
                'operationId' => 'application.servers.bulk-destroy',
                'summary' => 'Bulk delete servers',
                'description' => 'Deletes up to 100 servers including daemon and database cleanup.',
                'permission' => 'admin.servers.delete',
                'requestExample' => ['ids' => [10, 11]],
            ],

            // Application Database Hosts
            [
                'method' => 'GET',
                'path' => '/api/v1/application/database-hosts',
                'tag' => 'Application Database Hosts',
                'scope' => 'application',
                'operationId' => 'application.database-hosts.index',
                'summary' => 'List database hosts',
                'description' => 'Lists managed MySQL/MariaDB database hosts (passwords are never returned).',
                'permission' => 'admin.database_hosts.read',
                'paginated' => true,
                'query' => [
                    ['name' => 'node_id', 'type' => 'integer', 'description' => 'Filter by node ID.'],
                    ['name' => 'search', 'description' => 'Filter by name, host, or username.'],
                    ['name' => 'include', 'description' => 'Optional: node,databases.'],
                ],
            ],
            [
                'method' => 'POST',
                'path' => '/api/v1/application/database-hosts',
                'tag' => 'Application Database Hosts',
                'scope' => 'application',
                'operationId' => 'application.database-hosts.store',
                'summary' => 'Create a database host',
                'description' => 'Registers a database host with ValidNodeFqdn SSRF validation and encrypted password storage.',
                'permission' => 'admin.database_hosts.create',
                'status' => 201,
                'requestExample' => ['name' => 'EU MySQL 01', 'host' => 'db1.example.com', 'port' => 3306, 'username' => 'skyport_admin', 'password' => '<database-password>', 'max_databases' => 200, 'node_id' => 1],
            ],
            [
                'method' => 'GET',
                'path' => '/api/v1/application/database-hosts/{databaseHost}',
                'tag' => 'Application Database Hosts',
                'scope' => 'application',
                'operationId' => 'application.database-hosts.show',
                'summary' => 'Get a database host',
                'description' => 'Returns host details and provisioned server databases.',
                'permission' => 'admin.database_hosts.read',
            ],
            [
                'method' => 'PATCH',
                'path' => '/api/v1/application/database-hosts/{databaseHost}',
                'tag' => 'Application Database Hosts',
                'scope' => 'application',
                'operationId' => 'application.database-hosts.update',
                'summary' => 'Update a database host',
                'description' => 'Updates database host properties (omit password to keep existing secret).',
                'permission' => 'admin.database_hosts.update',
                'requestExample' => ['name' => 'EU MySQL 01', 'host' => 'db1.example.com', 'port' => 3306, 'username' => 'skyport_admin', 'max_databases' => 300],
            ],
            [
                'method' => 'POST',
                'path' => '/api/v1/application/database-hosts/{databaseHost}/test',
                'tag' => 'Application Database Hosts',
                'scope' => 'application',
                'operationId' => 'application.database-hosts.test',
                'summary' => 'Test database host connection',
                'description' => 'Tests live PDO connectivity to the database host.',
                'permission' => 'admin.database_hosts.test',
            ],
            [
                'method' => 'DELETE',
                'path' => '/api/v1/application/database-hosts/{databaseHost}',
                'tag' => 'Application Database Hosts',
                'scope' => 'application',
                'operationId' => 'application.database-hosts.destroy',
                'summary' => 'Delete a database host',
                'description' => 'Deletes a database host (blocked if active server databases exist).',
                'permission' => 'admin.database_hosts.delete',
                'status' => 204,
            ],
            [
                'method' => 'DELETE',
                'path' => '/api/v1/application/database-hosts/bulk',
                'tag' => 'Application Database Hosts',
                'scope' => 'application',
                'operationId' => 'application.database-hosts.bulk-destroy',
                'summary' => 'Bulk delete database hosts',
                'description' => 'Deletes up to 100 unused database hosts.',
                'permission' => 'admin.database_hosts.delete',
                'requestExample' => ['ids' => [2, 3]],
            ],

            // Application Activity, Settings & API Keys
            [
                'method' => 'GET',
                'path' => '/api/v1/application/activity',
                'tag' => 'Application System',
                'scope' => 'application',
                'operationId' => 'application.activity.index',
                'summary' => 'List global audit activity',
                'description' => 'Queries system-wide user and API activity logs.',
                'permission' => 'admin.activity.read',
                'paginated' => true,
                'query' => [
                    ['name' => 'user_id', 'type' => 'integer', 'description' => 'Filter by actor user ID.'],
                    ['name' => 'type', 'description' => 'Filter category: all, admin, api, auth, account, subusers, server.'],
                    ['name' => 'search', 'description' => 'Search action, path, method, or user.'],
                ],
            ],
            [
                'method' => 'GET',
                'path' => '/api/v1/application/settings',
                'tag' => 'Application System',
                'scope' => 'application',
                'operationId' => 'application.settings.show',
                'summary' => 'Get global panel settings',
                'description' => 'Reads application name, announcement banner, telemetry, allocation limits, and theme settings.',
                'permission' => 'admin.settings.read',
            ],
            [
                'method' => 'PATCH',
                'path' => '/api/v1/application/settings',
                'tag' => 'Application System',
                'scope' => 'application',
                'operationId' => 'application.settings.update',
                'summary' => 'Update global panel settings',
                'description' => 'Updates global Skyport settings using strict theme allowlists.',
                'permission' => 'admin.settings.update',
                'requestExample' => ['app_name' => 'Skyport Cloud', 'announcement_enabled' => false, 'telemetry_enabled' => true, 'allocations_enabled' => true, 'allocations_limit' => 5, 'theme' => 'magma'],
            ],
            [
                'method' => 'GET',
                'path' => '/api/v1/application/api-keys',
                'tag' => 'Application System',
                'scope' => 'application',
                'operationId' => 'application.api-keys.index',
                'summary' => 'List Application API keys',
                'description' => 'Lists administrator Application API keys (Client keys remain strictly isolated to the Client API and Panel Admin UI).',
                'permission' => 'admin.api_keys.read',
                'paginated' => true,
                'query' => [
                    ['name' => 'user_id', 'type' => 'integer', 'description' => 'Filter by owner user ID.'],
                    ['name' => 'active_only', 'type' => 'boolean', 'description' => 'Only return non-revoked, non-expired keys.'],
                    ['name' => 'search', 'description' => 'Search name, identifier, or owner email.'],
                ],
            ],
            [
                'method' => 'POST',
                'path' => '/api/v1/application/api-keys',
                'tag' => 'Application System',
                'scope' => 'application',
                'operationId' => 'application.api-keys.store',
                'summary' => 'Create an Application API key',
                'description' => 'Issues a child Application API key inheriting the authenticating key\'s permission, IP allowlist (CIDR containment), expiration, and rate-limit envelope.',
                'permission' => 'admin.api_keys.create',
                'status' => 201,
                'responseSchemaRef' => 'ApiKeyResponse',
                'requestExample' => ['name' => 'WHMCS Provisioner', 'permissions' => ['admin.users.*', 'admin.servers.*'], 'allowed_ips' => ['198.51.100.10']],
            ],
            [
                'method' => 'GET',
                'path' => '/api/v1/application/api-keys/{apiKey}',
                'tag' => 'Application System',
                'scope' => 'application',
                'operationId' => 'application.api-keys.show',
                'summary' => 'Get Application API key metadata',
                'description' => 'Inspects an Application API key\'s permissions, scopes, and usage timestamps (rejects Client keys with 403).',
                'permission' => 'admin.api_keys.read',
                'responseSchemaRef' => 'ApiKeyResponse',
            ],
            [
                'method' => 'PATCH',
                'path' => '/api/v1/application/api-keys/{apiKey}',
                'tag' => 'Application System',
                'scope' => 'application',
                'operationId' => 'application.api-keys.update',
                'summary' => 'Update or revoke an Application API key',
                'description' => 'Modifies permissions, IP allowlist, expiration, rate limit, or revocation status within the parent envelope. Revoking cascades to all child keys.',
                'permission' => 'admin.api_keys.update',
                'responseSchemaRef' => 'ApiKeyResponse',
                'requestExample' => ['revoked' => true],
            ],
            [
                'method' => 'DELETE',
                'path' => '/api/v1/application/api-keys/{apiKey}',
                'tag' => 'Application System',
                'scope' => 'application',
                'operationId' => 'application.api-keys.destroy',
                'summary' => 'Delete an Application API key',
                'description' => 'Permanently deletes an Application API key (and any delegated descendants) and evicts cached credentials.',
                'permission' => 'admin.api_keys.delete',
                'status' => 204,
            ],
            [
                'method' => 'DELETE',
                'path' => '/api/v1/application/api-keys/bulk',
                'tag' => 'Application System',
                'scope' => 'application',
                'operationId' => 'application.api-keys.bulk-destroy',
                'summary' => 'Bulk delete Application API keys',
                'description' => 'Deletes up to 100 Application API keys within the parent envelope and evicts their cache entries.',
                'permission' => 'admin.api_keys.delete',
                'requestExample' => ['ids' => [7, 8]],
            ],
        ];
    }
}
