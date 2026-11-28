export type ServerAccess = {
    isOwner: boolean;
    isAdmin: boolean;
    canManageUsers: boolean;
    permissions: string[];
};

export const PERMISSION_LABELS: Record<string, string> = {
    'control.console': 'Console access',
    'control.start': 'Start server',
    'control.stop': 'Stop server',
    'control.restart': 'Restart server',
    'control.kill': 'Kill server',
    'file.read': 'Read files',
    'file.create': 'Create & upload files',
    'file.update': 'Edit & move files',
    'file.delete': 'Delete files',
    'file.sftp': 'SFTP access',
    'backup.read': 'View backups',
    'backup.create': 'Create backups',
    'backup.download': 'Download backups',
    'backup.restore': 'Restore backups',
    'backup.delete': 'Delete backups',
    'database.read': 'View databases',
    'database.create': 'Create databases',
    'database.update': 'Rotate passwords',
    'database.delete': 'Delete databases',
    'database.view_password': 'View database passwords',
    'allocation.read': 'View allocations',
    'allocation.create': 'Add allocations',
    'allocation.update': 'Set primary allocation',
    'allocation.delete': 'Release allocations',
    'firewall.read': 'View firewall rules',
    'firewall.create': 'Create firewall rules',
    'firewall.delete': 'Delete firewall rules',
    'settings.read': 'View settings',
    'settings.rename': 'Rename server',
    'settings.startup': 'Change Docker image',
    'user.read': 'View subusers',
};

export function hasServerPermission(
    serverAccess: ServerAccess | null | undefined,
    permission: string,
): boolean {
    if (!serverAccess) {
        return true;
    }

    if (
        serverAccess.isOwner ||
        serverAccess.isAdmin ||
        serverAccess.permissions.includes('*')
    ) {
        return true;
    }

    return serverAccess.permissions.includes(permission);
}

export function hasAnyServerPermission(
    serverAccess: ServerAccess | null | undefined,
    permissions: string[],
): boolean {
    return permissions.some((permission) =>
        hasServerPermission(serverAccess, permission),
    );
}

export function formatPermissionLabel(permission: string): string {
    return PERMISSION_LABELS[permission] ?? permission;
}
