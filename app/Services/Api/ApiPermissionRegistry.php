<?php

namespace App\Services\Api;

use App\Models\ApiKey;
use App\Models\ServerUser;

class ApiPermissionRegistry
{
    /**
     * Granular Client API permission groups (reusing ServerUser subuser groups).
     *
     * @return list<array{
     *     id: string,
     *     label: string,
     *     description: string,
     *     permissions: list<array{key: string, label: string, description: string}>
     * }>
     */
    public function clientPermissionGroups(): array
    {
        $groups = [
            [
                'id' => 'account',
                'label' => 'Account & API Keys',
                'description' => 'Manage profile details, password, sessions, activity, and personal API keys.',
                'permissions' => [
                    [
                        'key' => 'account.read',
                        'label' => 'View account',
                        'description' => 'Read user profile information and permission metadata.',
                    ],
                    [
                        'key' => 'account.update',
                        'label' => 'Update account',
                        'description' => 'Update name and password-confirmed email address.',
                    ],
                    [
                        'key' => 'account.password',
                        'label' => 'Change password',
                        'description' => 'Update account password using current password confirmation.',
                    ],
                    [
                        'key' => 'account.activity.read',
                        'label' => 'View activity',
                        'description' => 'List personal security and audit activity events.',
                    ],
                    [
                        'key' => 'account.sessions.read',
                        'label' => 'View sessions',
                        'description' => 'List active authenticated web sessions.',
                    ],
                    [
                        'key' => 'account.sessions.delete',
                        'label' => 'Revoke sessions',
                        'description' => 'Terminate other active web sessions.',
                    ],
                    [
                        'key' => 'account.api_keys.read',
                        'label' => 'View API keys',
                        'description' => 'List personal Client API keys and metadata.',
                    ],
                    [
                        'key' => 'account.api_keys.create',
                        'label' => 'Create API keys',
                        'description' => 'Issue new Client API keys up to this key\'s own permissions.',
                    ],
                    [
                        'key' => 'account.api_keys.update',
                        'label' => 'Update API keys',
                        'description' => 'Modify permissions, IP rules, or expiration on owned Client API keys.',
                    ],
                    [
                        'key' => 'account.api_keys.delete',
                        'label' => 'Revoke API keys',
                        'description' => 'Revoke or delete personal Client API keys.',
                    ],
                ],
            ],
            [
                'id' => 'server',
                'label' => 'Server Overview',
                'description' => 'Discover and inspect servers accessible to the user.',
                'permissions' => [
                    [
                        'key' => 'server.read',
                        'label' => 'List & inspect servers',
                        'description' => 'View server lists, resource allocations, node status, and effective permissions.',
                    ],
                ],
            ],
        ];

        foreach (ServerUser::permissionGroups() as $group) {
            if ($group['id'] === 'control') {
                $group['permissions'][] = [
                    'key' => 'control.reinstall',
                    'label' => 'Reinstall server',
                    'description' => 'Trigger a destructive server reinstall via the daemon (server owner or administrator only).',
                ];
            }

            if ($group['id'] === 'settings') {
                $group['permissions'][] = [
                    'key' => 'user.create',
                    'label' => 'Add subusers',
                    'description' => 'Invite subusers to servers owned by this account.',
                ];
                $group['permissions'][] = [
                    'key' => 'user.update',
                    'label' => 'Update subusers',
                    'description' => 'Modify subuser permissions on servers owned by this account.',
                ];
                $group['permissions'][] = [
                    'key' => 'user.delete',
                    'label' => 'Remove subusers',
                    'description' => 'Revoke subuser access on servers owned by this account.',
                ];
            }

            $groups[] = $group;
        }

        $groups[] = [
            'id' => 'workflow',
            'label' => 'Workflows',
            'description' => 'Automation graphs for scheduled tasks, triggers, and webhooks (owner/admin only).',
            'permissions' => [
                [
                    'key' => 'workflow.read',
                    'label' => 'View workflows',
                    'description' => 'List and inspect server automation workflows.',
                ],
                [
                    'key' => 'workflow.create',
                    'label' => 'Create workflows',
                    'description' => 'Create new server workflows.',
                ],
                [
                    'key' => 'workflow.update',
                    'label' => 'Update workflows',
                    'description' => 'Edit workflow graphs, nodes, edges, and enabled state.',
                ],
                [
                    'key' => 'workflow.delete',
                    'label' => 'Delete workflows',
                    'description' => 'Remove automation workflows from a server.',
                ],
            ],
        ];

        $groups[] = [
            'id' => 'interconnect',
            'label' => 'Interconnects',
            'description' => 'Private node-scoped networks connecting multiple servers (owner/admin only).',
            'permissions' => [
                [
                    'key' => 'interconnect.read',
                    'label' => 'View interconnects',
                    'description' => 'List private interconnects and eligible node servers.',
                ],
                [
                    'key' => 'interconnect.create',
                    'label' => 'Create interconnects',
                    'description' => 'Create new node-scoped private interconnects.',
                ],
                [
                    'key' => 'interconnect.update',
                    'label' => 'Manage memberships',
                    'description' => 'Join, leave, add, or remove owned servers in interconnects.',
                ],
                [
                    'key' => 'interconnect.delete',
                    'label' => 'Delete interconnects',
                    'description' => 'Delete private interconnects.',
                ],
            ],
        ];

        return $groups;
    }

    /**
     * Granular Application (Admin) API permission groups.
     *
     * @return list<array{
     *     id: string,
     *     label: string,
     *     description: string,
     *     permissions: list<array{key: string, label: string, description: string}>
     * }>
     */
    public function applicationPermissionGroups(): array
    {
        return [
            [
                'id' => 'admin.overview',
                'label' => 'System Overview',
                'description' => 'Panel version, protocol metadata, and global infrastructure statistics.',
                'permissions' => [
                    [
                        'key' => 'admin.overview.read',
                        'label' => 'View overview',
                        'description' => 'Read system stats, 30-day trends, and node capacity summaries.',
                    ],
                ],
            ],
            [
                'id' => 'admin.users',
                'label' => 'Users',
                'description' => 'Manage panel user accounts and suspension states.',
                'permissions' => [
                    [
                        'key' => 'admin.users.read',
                        'label' => 'View users',
                        'description' => 'List and inspect panel user accounts.',
                    ],
                    [
                        'key' => 'admin.users.create',
                        'label' => 'Create users',
                        'description' => 'Provision new user or admin accounts.',
                    ],
                    [
                        'key' => 'admin.users.update',
                        'label' => 'Update users',
                        'description' => 'Modify user profiles and email addresses.',
                    ],
                    [
                        'key' => 'admin.users.suspend',
                        'label' => 'Suspend & unsuspend',
                        'description' => 'Suspend or restore user account access.',
                    ],
                    [
                        'key' => 'admin.users.delete',
                        'label' => 'Delete users',
                        'description' => 'Delete user accounts and clean up owned servers.',
                    ],
                ],
            ],
            [
                'id' => 'admin.locations',
                'label' => 'Locations',
                'description' => 'Geographic datacenter locations for nodes.',
                'permissions' => [
                    [
                        'key' => 'admin.locations.read',
                        'label' => 'View locations',
                        'description' => 'List and inspect datacenter locations.',
                    ],
                    [
                        'key' => 'admin.locations.create',
                        'label' => 'Create locations',
                        'description' => 'Register new datacenter locations.',
                    ],
                    [
                        'key' => 'admin.locations.update',
                        'label' => 'Update locations',
                        'description' => 'Edit existing location names and countries.',
                    ],
                    [
                        'key' => 'admin.locations.delete',
                        'label' => 'Delete locations',
                        'description' => 'Delete locations.',
                    ],
                ],
            ],
            [
                'id' => 'admin.nodes',
                'label' => 'Nodes & Allocations',
                'description' => 'Daemon hosts, enrollment tokens, and IP/port allocation pools.',
                'permissions' => [
                    [
                        'key' => 'admin.nodes.read',
                        'label' => 'View nodes',
                        'description' => 'List and inspect infrastructure nodes and status.',
                    ],
                    [
                        'key' => 'admin.nodes.create',
                        'label' => 'Create nodes',
                        'description' => 'Register new skyportd daemon nodes.',
                    ],
                    [
                        'key' => 'admin.nodes.update',
                        'label' => 'Update nodes',
                        'description' => 'Update node settings and push config sync to skyportd.',
                    ],
                    [
                        'key' => 'admin.nodes.delete',
                        'label' => 'Delete nodes',
                        'description' => 'Remove nodes from the panel.',
                    ],
                    [
                        'key' => 'admin.nodes.configure',
                        'label' => 'Issue configuration token',
                        'description' => 'Generate one-time daemon enrollment tokens.',
                    ],
                    [
                        'key' => 'admin.allocations.read',
                        'label' => 'View node allocations',
                        'description' => 'List IP/port allocations on nodes.',
                    ],
                    [
                        'key' => 'admin.allocations.create',
                        'label' => 'Create node allocations',
                        'description' => 'Create single ports or port ranges on a node.',
                    ],
                    [
                        'key' => 'admin.allocations.delete',
                        'label' => 'Delete node allocations',
                        'description' => 'Remove unassigned allocations from nodes.',
                    ],
                ],
            ],
            [
                'id' => 'admin.cargo',
                'label' => 'Cargo & Depot',
                'description' => 'Server definitions (.cargofile, Pterodactyl imports) and Depot catalog.',
                'permissions' => [
                    [
                        'key' => 'admin.cargo.read',
                        'label' => 'View cargo',
                        'description' => 'List and inspect installed cargo definitions.',
                    ],
                    [
                        'key' => 'admin.cargo.create',
                        'label' => 'Create cargo',
                        'description' => 'Create starter cargo definitions.',
                    ],
                    [
                        'key' => 'admin.cargo.import',
                        'label' => 'Import cargo',
                        'description' => 'Import .cargofile or Pterodactyl egg definitions.',
                    ],
                    [
                        'key' => 'admin.cargo.update',
                        'label' => 'Update cargo',
                        'description' => 'Update cargo definitions.',
                    ],
                    [
                        'key' => 'admin.cargo.delete',
                        'label' => 'Delete cargo',
                        'description' => 'Delete cargo definitions.',
                    ],
                    [
                        'key' => 'admin.depot.read',
                        'label' => 'View depot',
                        'description' => 'List curated Depot catalog entries and installation status.',
                    ],
                    [
                        'key' => 'admin.depot.install',
                        'label' => 'Install from depot',
                        'description' => 'Install curated cargo definitions from the Depot.',
                    ],
                    [
                        'key' => 'admin.depot.delete',
                        'label' => 'Uninstall depot cargo',
                        'description' => 'Remove Depot-installed cargo when unused.',
                    ],
                ],
            ],
            [
                'id' => 'admin.servers',
                'label' => 'Servers',
                'description' => 'Full infrastructure server provisioning, startup overrides, transfers, and deletion.',
                'permissions' => [
                    [
                        'key' => 'admin.servers.read',
                        'label' => 'View servers',
                        'description' => 'List and inspect all panel servers.',
                    ],
                    [
                        'key' => 'admin.servers.create',
                        'label' => 'Create servers',
                        'description' => 'Provision new servers and sync to skyportd.',
                    ],
                    [
                        'key' => 'admin.servers.update',
                        'label' => 'Update servers',
                        'description' => 'Update resource limits, primary allocation, or owner.',
                    ],
                    [
                        'key' => 'admin.servers.startup',
                        'label' => 'Update server startup',
                        'description' => 'Modify startup overrides, image overrides, and environment variables.',
                    ],
                    [
                        'key' => 'admin.servers.transfer',
                        'label' => 'Transfer servers',
                        'description' => 'Initiate or cancel cross-node server transfers.',
                    ],
                    [
                        'key' => 'admin.servers.reinstall',
                        'label' => 'Reinstall servers',
                        'description' => 'Trigger server reinstallation on skyportd.',
                    ],
                    [
                        'key' => 'admin.servers.install_log',
                        'label' => 'Read install logs',
                        'description' => 'Download server install logs from skyportd.',
                    ],
                    [
                        'key' => 'admin.servers.delete',
                        'label' => 'Delete servers',
                        'description' => 'Delete servers and clean up remote daemon state and databases.',
                    ],
                ],
            ],
            [
                'id' => 'admin.database_hosts',
                'label' => 'Database Hosts',
                'description' => 'Managed MySQL/MariaDB hosts used for server database provisioning.',
                'permissions' => [
                    [
                        'key' => 'admin.database_hosts.read',
                        'label' => 'View database hosts',
                        'description' => 'List and inspect database hosts.',
                    ],
                    [
                        'key' => 'admin.database_hosts.create',
                        'label' => 'Create database hosts',
                        'description' => 'Register new database hosts.',
                    ],
                    [
                        'key' => 'admin.database_hosts.update',
                        'label' => 'Update database hosts',
                        'description' => 'Edit host credentials, capacity, or node binding.',
                    ],
                    [
                        'key' => 'admin.database_hosts.test',
                        'label' => 'Test connections',
                        'description' => 'Verify connectivity to database hosts.',
                    ],
                    [
                        'key' => 'admin.database_hosts.delete',
                        'label' => 'Delete database hosts',
                        'description' => 'Remove unused database hosts.',
                    ],
                ],
            ],
            [
                'id' => 'admin.system',
                'label' => 'Activity, Settings & API Keys',
                'description' => 'Audit logs, global panel settings, and API key administration.',
                'permissions' => [
                    [
                        'key' => 'admin.activity.read',
                        'label' => 'View audit activity',
                        'description' => 'Query panel-wide user and API audit logs.',
                    ],
                    [
                        'key' => 'admin.settings.read',
                        'label' => 'View panel settings',
                        'description' => 'Read application name, announcement, telemetry, allocation, and theme settings.',
                    ],
                    [
                        'key' => 'admin.settings.update',
                        'label' => 'Update panel settings',
                        'description' => 'Modify global panel configuration settings.',
                    ],
                    [
                        'key' => 'admin.api_keys.read',
                        'label' => 'View Application API keys',
                        'description' => 'List and inspect Application API keys.',
                    ],
                    [
                        'key' => 'admin.api_keys.create',
                        'label' => 'Create Application API keys',
                        'description' => 'Issue new Application API keys within the authenticating key envelope.',
                    ],
                    [
                        'key' => 'admin.api_keys.update',
                        'label' => 'Update Application API keys',
                        'description' => 'Update permissions, allowlists, rate limits, or revocation state on Application API keys.',
                    ],
                    [
                        'key' => 'admin.api_keys.delete',
                        'label' => 'Delete Application API keys',
                        'description' => 'Permanently delete Application API keys.',
                    ],
                ],
            ],
            [
                'id' => 'root',
                'label' => 'Root Privileges',
                'description' => 'Root-equivalent permissions excluded from admin.* and admin.users.* wildcards.',
                'permissions' => [
                    [
                        'key' => 'root.manage_admins',
                        'label' => 'Manage administrators',
                        'description' => 'Root-equivalent: create administrator accounts, grant/revoke is_admin, and modify, suspend, or delete administrator accounts.',
                    ],
                    [
                        'key' => 'root.manage_passwords',
                        'label' => 'Reset user passwords and emails',
                        'description' => 'Reset user passwords or change user email addresses through the Application API.',
                    ],
                ],
            ],
        ];
    }

    /**
     * @return list<array{
     *     id: string,
     *     label: string,
     *     description: string,
     *     permissions: list<array{key: string, label: string, description: string}>
     * }>
     */
    public function groupsForType(string $type): array
    {
        return $type === ApiKey::TYPE_APPLICATION
            ? $this->applicationPermissionGroups()
            : $this->clientPermissionGroups();
    }

    /**
     * @return list<string>
     */
    public function availablePermissionsForType(string $type): array
    {
        $keys = [];

        foreach ($this->groupsForType($type) as $group) {
            foreach ($group['permissions'] as $permission) {
                $keys[] = $permission['key'];
            }
        }

        return $keys;
    }

    /**
     * @return list<string>
     */
    public function wildcardTokensForType(string $type): array
    {
        $wildcards = ['*'];

        foreach ($this->groupsForType($type) as $group) {
            foreach ($group['permissions'] as $permission) {
                $parts = explode('.', $permission['key']);
                if (count($parts) >= 2) {
                    array_pop($parts);
                    $wildcards[] = implode('.', $parts).'.*';
                }
            }
        }

        return array_values(array_unique($wildcards));
    }

    /**
     * @return list<string>
     */
    public function allowedInputPermissionsForType(string $type): array
    {
        return array_values(array_unique([
            ...$this->availablePermissionsForType($type),
            ...$this->wildcardTokensForType($type),
        ]));
    }

    /**
     * Expand granted permissions (including wildcards) into canonical permission keys for the given key type.
     *
     * @param  list<string>  $granted
     * @return list<string>
     */
    public function expandGrantedPermissions(string $type, array $granted): array
    {
        $available = $this->availablePermissionsForType($type);
        $resolved = [];

        foreach ($available as $permission) {
            if (ApiKey::permissionsSatisfy($granted, $permission)) {
                $resolved[] = $permission;
            }
        }

        return $resolved;
    }

    /**
     * Ensure every requested permission is satisfied by the parent key's granted permissions.
     * Prevents privilege escalation when managing API keys via the API itself.
     *
     * @param  list<string>  $requested
     * @param  list<string>  $parentGranted
     */
    public function isSubsetOf(string $type, array $requested, array $parentGranted): bool
    {
        if (in_array('*', $parentGranted, true)) {
            return true;
        }

        $expandedParent = $this->expandGrantedPermissions($type, $parentGranted);
        $expandedRequested = $this->expandGrantedPermissions($type, $requested);

        if ($expandedRequested === []) {
            return false;
        }

        foreach ($expandedRequested as $permission) {
            if (! in_array($permission, $expandedParent, true)) {
                return false;
            }
        }

        return true;
    }
}
