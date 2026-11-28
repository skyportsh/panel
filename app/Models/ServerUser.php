<?php

namespace App\Models;

use Database\Factories\ServerUserFactory;
use Illuminate\Database\Eloquent\Attributes\Fillable;
use Illuminate\Database\Eloquent\Factories\HasFactory;
use Illuminate\Database\Eloquent\Model;
use Illuminate\Database\Eloquent\Relations\BelongsTo;

#[Fillable(['server_id', 'user_id', 'email', 'permissions'])]
class ServerUser extends Model
{
    /** @use HasFactory<ServerUserFactory> */
    use HasFactory;

    // Granular permissions
    public const PERMISSION_CONTROL_CONSOLE = 'control.console';

    public const PERMISSION_CONTROL_START = 'control.start';

    public const PERMISSION_CONTROL_STOP = 'control.stop';

    public const PERMISSION_CONTROL_RESTART = 'control.restart';

    public const PERMISSION_CONTROL_KILL = 'control.kill';

    public const PERMISSION_FILE_READ = 'file.read';

    public const PERMISSION_FILE_CREATE = 'file.create';

    public const PERMISSION_FILE_UPDATE = 'file.update';

    public const PERMISSION_FILE_DELETE = 'file.delete';

    public const PERMISSION_FILE_SFTP = 'file.sftp';

    public const PERMISSION_BACKUP_READ = 'backup.read';

    public const PERMISSION_BACKUP_CREATE = 'backup.create';

    public const PERMISSION_BACKUP_DOWNLOAD = 'backup.download';

    public const PERMISSION_BACKUP_RESTORE = 'backup.restore';

    public const PERMISSION_BACKUP_DELETE = 'backup.delete';

    public const PERMISSION_DATABASE_READ = 'database.read';

    public const PERMISSION_DATABASE_CREATE = 'database.create';

    public const PERMISSION_DATABASE_UPDATE = 'database.update';

    public const PERMISSION_DATABASE_DELETE = 'database.delete';

    public const PERMISSION_DATABASE_VIEW_PASSWORD = 'database.view_password';

    public const PERMISSION_ALLOCATION_READ = 'allocation.read';

    public const PERMISSION_ALLOCATION_CREATE = 'allocation.create';

    public const PERMISSION_ALLOCATION_UPDATE = 'allocation.update';

    public const PERMISSION_ALLOCATION_DELETE = 'allocation.delete';

    public const PERMISSION_FIREWALL_READ = 'firewall.read';

    public const PERMISSION_FIREWALL_CREATE = 'firewall.create';

    public const PERMISSION_FIREWALL_DELETE = 'firewall.delete';

    public const PERMISSION_SETTINGS_READ = 'settings.read';

    public const PERMISSION_SETTINGS_RENAME = 'settings.rename';

    public const PERMISSION_SETTINGS_STARTUP = 'settings.startup';

    public const PERMISSION_USER_READ = 'user.read';

    // Legacy group keys retained for backward compatibility with existing rows and tests
    public const PERMISSION_CONSOLE = 'console';

    public const PERMISSION_FILES = 'files';

    public const PERMISSION_POWER = 'power';

    public const PERMISSION_SETTINGS = 'settings';

    public const PERMISSION_ALLOCATIONS = 'allocations';

    public const PERMISSION_FIREWALL = 'firewall';

    public const PERMISSION_USERS = 'users';

    /**
     * @var array<string, list<string>>
     */
    private const array LEGACY_PERMISSION_MAP = [
        self::PERMISSION_CONSOLE => [
            self::PERMISSION_CONTROL_CONSOLE,
        ],
        self::PERMISSION_POWER => [
            self::PERMISSION_CONTROL_START,
            self::PERMISSION_CONTROL_STOP,
            self::PERMISSION_CONTROL_RESTART,
            self::PERMISSION_CONTROL_KILL,
        ],
        self::PERMISSION_FILES => [
            self::PERMISSION_FILE_READ,
            self::PERMISSION_FILE_CREATE,
            self::PERMISSION_FILE_UPDATE,
            self::PERMISSION_FILE_DELETE,
            self::PERMISSION_FILE_SFTP,
            self::PERMISSION_BACKUP_READ,
            self::PERMISSION_BACKUP_CREATE,
            self::PERMISSION_BACKUP_DOWNLOAD,
            self::PERMISSION_BACKUP_RESTORE,
            self::PERMISSION_BACKUP_DELETE,
        ],
        self::PERMISSION_ALLOCATIONS => [
            self::PERMISSION_ALLOCATION_READ,
            self::PERMISSION_ALLOCATION_CREATE,
            self::PERMISSION_ALLOCATION_UPDATE,
            self::PERMISSION_ALLOCATION_DELETE,
        ],
        self::PERMISSION_FIREWALL => [
            self::PERMISSION_FIREWALL_READ,
            self::PERMISSION_FIREWALL_CREATE,
            self::PERMISSION_FIREWALL_DELETE,
        ],
        self::PERMISSION_SETTINGS => [
            self::PERMISSION_SETTINGS_READ,
            self::PERMISSION_SETTINGS_RENAME,
            self::PERMISSION_SETTINGS_STARTUP,
        ],
        self::PERMISSION_USERS => [
            self::PERMISSION_USER_READ,
        ],
    ];

    /**
     * @return list<array{
     *     id: string,
     *     label: string,
     *     description: string,
     *     permissions: list<array{key: string, label: string, description: string}>
     * }>
     */
    public static function permissionGroups(): array
    {
        return [
            [
                'id' => 'control',
                'label' => 'Console & Power',
                'description' => 'Live console output, commands, and power signals.',
                'permissions' => [
                    [
                        'key' => self::PERMISSION_CONTROL_CONSOLE,
                        'label' => 'Console access',
                        'description' => 'View console output, resource stats, and send commands.',
                    ],
                    [
                        'key' => self::PERMISSION_CONTROL_START,
                        'label' => 'Start server',
                        'description' => 'Start the server when offline.',
                    ],
                    [
                        'key' => self::PERMISSION_CONTROL_STOP,
                        'label' => 'Stop server',
                        'description' => 'Gracefully stop a running server.',
                    ],
                    [
                        'key' => self::PERMISSION_CONTROL_RESTART,
                        'label' => 'Restart server',
                        'description' => 'Restart the server process.',
                    ],
                    [
                        'key' => self::PERMISSION_CONTROL_KILL,
                        'label' => 'Kill server',
                        'description' => 'Forcibly terminate the server process.',
                    ],
                ],
            ],
            [
                'id' => 'file',
                'label' => 'Files & SFTP',
                'description' => 'File manager and SFTP operations.',
                'permissions' => [
                    [
                        'key' => self::PERMISSION_FILE_READ,
                        'label' => 'Read files',
                        'description' => 'Browse directories and read file contents.',
                    ],
                    [
                        'key' => self::PERMISSION_FILE_CREATE,
                        'label' => 'Create & upload',
                        'description' => 'Create files/folders, upload, copy, archive, and extract.',
                    ],
                    [
                        'key' => self::PERMISSION_FILE_UPDATE,
                        'label' => 'Edit & move',
                        'description' => 'Edit contents, rename, move, and change file modes.',
                    ],
                    [
                        'key' => self::PERMISSION_FILE_DELETE,
                        'label' => 'Delete files',
                        'description' => 'Permanently delete files and directories.',
                    ],
                    [
                        'key' => self::PERMISSION_FILE_SFTP,
                        'label' => 'SFTP access',
                        'description' => 'Connect to server files over SFTP.',
                    ],
                ],
            ],
            [
                'id' => 'backup',
                'label' => 'Backups',
                'description' => 'Server snapshot creation, restoration, and cleanup.',
                'permissions' => [
                    [
                        'key' => self::PERMISSION_BACKUP_READ,
                        'label' => 'View backups',
                        'description' => 'List server backups and check their status.',
                    ],
                    [
                        'key' => self::PERMISSION_BACKUP_CREATE,
                        'label' => 'Create backups',
                        'description' => 'Trigger new server backups.',
                    ],
                    [
                        'key' => self::PERMISSION_BACKUP_DOWNLOAD,
                        'label' => 'Download backups',
                        'description' => 'Download completed backup archives.',
                    ],
                    [
                        'key' => self::PERMISSION_BACKUP_RESTORE,
                        'label' => 'Restore backups',
                        'description' => 'Restore server files from a completed backup.',
                    ],
                    [
                        'key' => self::PERMISSION_BACKUP_DELETE,
                        'label' => 'Delete backups',
                        'description' => 'Delete server backups permanently.',
                    ],
                ],
            ],
            [
                'id' => 'database',
                'label' => 'Databases',
                'description' => 'Database creation, connection details, password rotation, and removal.',
                'permissions' => [
                    [
                        'key' => self::PERMISSION_DATABASE_READ,
                        'label' => 'View databases',
                        'description' => 'List server databases, hosts, usernames, and allowed connection hosts.',
                    ],
                    [
                        'key' => self::PERMISSION_DATABASE_CREATE,
                        'label' => 'Create databases',
                        'description' => 'Provision new databases within the server database limit.',
                    ],
                    [
                        'key' => self::PERMISSION_DATABASE_UPDATE,
                        'label' => 'Rotate passwords',
                        'description' => 'Regenerate credentials for existing server databases.',
                    ],
                    [
                        'key' => self::PERMISSION_DATABASE_DELETE,
                        'label' => 'Delete databases',
                        'description' => 'Permanently drop server databases and their users.',
                    ],
                    [
                        'key' => self::PERMISSION_DATABASE_VIEW_PASSWORD,
                        'label' => 'View passwords',
                        'description' => 'Reveal and copy database passwords and full connection strings.',
                    ],
                ],
            ],
            [
                'id' => 'allocation',
                'label' => 'Allocations',
                'description' => 'Network IP and port allocation controls.',
                'permissions' => [
                    [
                        'key' => self::PERMISSION_ALLOCATION_READ,
                        'label' => 'View allocations',
                        'description' => 'View ports assigned to this server.',
                    ],
                    [
                        'key' => self::PERMISSION_ALLOCATION_CREATE,
                        'label' => 'Add allocations',
                        'description' => 'Claim extra port allocations for this server.',
                    ],
                    [
                        'key' => self::PERMISSION_ALLOCATION_UPDATE,
                        'label' => 'Set primary',
                        'description' => 'Change the primary connection port.',
                    ],
                    [
                        'key' => self::PERMISSION_ALLOCATION_DELETE,
                        'label' => 'Release allocations',
                        'description' => 'Remove extra allocations from this server.',
                    ],
                ],
            ],
            [
                'id' => 'firewall',
                'label' => 'Firewall',
                'description' => 'Inbound and outbound traffic filtering rules.',
                'permissions' => [
                    [
                        'key' => self::PERMISSION_FIREWALL_READ,
                        'label' => 'View rules',
                        'description' => 'View configured firewall rules.',
                    ],
                    [
                        'key' => self::PERMISSION_FIREWALL_CREATE,
                        'label' => 'Create rules',
                        'description' => 'Add new inbound or outbound firewall rules.',
                    ],
                    [
                        'key' => self::PERMISSION_FIREWALL_DELETE,
                        'label' => 'Delete rules',
                        'description' => 'Remove existing firewall rules.',
                    ],
                ],
            ],
            [
                'id' => 'settings',
                'label' => 'Settings & Access',
                'description' => 'Server configuration and subuser visibility.',
                'permissions' => [
                    [
                        'key' => self::PERMISSION_SETTINGS_READ,
                        'label' => 'View settings',
                        'description' => 'View server settings, SFTP info, and interconnects.',
                    ],
                    [
                        'key' => self::PERMISSION_SETTINGS_RENAME,
                        'label' => 'Rename server',
                        'description' => 'Update the server display name.',
                    ],
                    [
                        'key' => self::PERMISSION_SETTINGS_STARTUP,
                        'label' => 'Change Docker image',
                        'description' => 'Update the runtime Docker image.',
                    ],
                    [
                        'key' => self::PERMISSION_USER_READ,
                        'label' => 'View subusers',
                        'description' => 'View subusers assigned to this server.',
                    ],
                ],
            ],
        ];
    }

    /**
     * @return list<string>
     */
    public static function availablePermissions(): array
    {
        $keys = [];

        foreach (self::permissionGroups() as $group) {
            foreach ($group['permissions'] as $permission) {
                $keys[] = $permission['key'];
            }
        }

        return $keys;
    }

    public static function permissionForPowerSignal(string $signal): ?string
    {
        return match ($signal) {
            'start' => self::PERMISSION_CONTROL_START,
            'stop' => self::PERMISSION_CONTROL_STOP,
            'restart' => self::PERMISSION_CONTROL_RESTART,
            'kill' => self::PERMISSION_CONTROL_KILL,
            default => null,
        };
    }

    /**
     * Expand stored permissions (including any legacy umbrella keys) into canonical granular keys.
     *
     * @param  array<int, string>  $permissions
     * @return list<string>
     */
    public static function expandPermissions(array $permissions): array
    {
        $available = array_flip(self::availablePermissions());
        $expanded = [];

        foreach ($permissions as $permission) {
            if (! is_string($permission)) {
                continue;
            }

            if (isset(self::LEGACY_PERMISSION_MAP[$permission])) {
                foreach (self::LEGACY_PERMISSION_MAP[$permission] as $mapped) {
                    $expanded[$mapped] = true;
                }

                continue;
            }

            if (isset($available[$permission])) {
                $expanded[$permission] = true;
            }
        }

        return array_values(array_keys($expanded));
    }

    public function server(): BelongsTo
    {
        return $this->belongsTo(Server::class);
    }

    public function user(): BelongsTo
    {
        return $this->belongsTo(User::class);
    }

    public function effectiveEmail(): string
    {
        return mb_strtolower(trim((string) ($this->user?->email ?? $this->email)));
    }

    /**
     * @return list<string>
     */
    public function permissionList(): array
    {
        $permissions = $this->permissions;

        if (is_string($permissions)) {
            $permissions = json_decode($permissions, true);
        }

        return is_array($permissions) ? array_values($permissions) : [];
    }

    /**
     * @return list<string>
     */
    public function expandedPermissions(): array
    {
        return self::expandPermissions($this->permissionList());
    }

    public function hasPermission(string $permission): bool
    {
        $raw = $this->permissionList();

        if (in_array($permission, $raw, true)) {
            return true;
        }

        $expanded = self::expandPermissions($raw);

        if (in_array($permission, $expanded, true)) {
            return true;
        }

        if (isset(self::LEGACY_PERMISSION_MAP[$permission])) {
            foreach (self::LEGACY_PERMISSION_MAP[$permission] as $granular) {
                if (in_array($granular, $expanded, true)) {
                    return true;
                }
            }
        }

        return false;
    }

    /**
     * @param  list<string>  $permissions
     */
    public function hasAnyPermission(array $permissions): bool
    {
        foreach ($permissions as $permission) {
            if ($this->hasPermission($permission)) {
                return true;
            }
        }

        return false;
    }

    protected function casts(): array
    {
        return [
            'permissions' => 'array',
        ];
    }
}
