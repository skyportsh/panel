import { usePage } from '@inertiajs/react';
import { History, HardDrive, KeyRound, Package } from 'lucide-react';
import { useMemo } from 'react';
import AuditLogIcon from '@/components/audit-log-icon';
import BackupsIcon from '@/components/backups-icon';
import CargoBayIcon from '@/components/cargo-bay-icon';
import CargoIcon from '@/components/cargo-icon';
import ConsoleIcon from '@/components/console-icon';
import DashboardIcon from '@/components/dashboard-icon';
import DatabasesIcon from '@/components/databases-icon';
import FilesIcon from '@/components/files-icon';
import LocationsIcon from '@/components/locations-icon';
import NetworkingIcon from '@/components/networking-icon';
import NodesIcon from '@/components/nodes-icon';
import ServerIcon from '@/components/server-icon';
import ServerUsersIcon from '@/components/server-users-icon';
import SettingsIcon from '@/components/settings-icon';
import UsersIcon from '@/components/users-icon';
import WorkflowsIcon from '@/components/workflows-icon';
import {
    hasAnyServerPermission,
    hasServerPermission,
    type ServerAccess,
} from '@/lib/server-permissions';
import { home } from '@/routes';
import { index as adminApiKeys } from '@/routes/admin/api-keys';
import { index as adminCargo } from '@/routes/admin/cargo';
import { index as adminCargoBays } from '@/routes/admin/cargo-bays';
import { index as adminDatabases } from '@/routes/admin/databases';
import { index as adminDepot } from '@/routes/admin/depot';
import { index as adminLocations } from '@/routes/admin/locations';
import { index as adminNodes } from '@/routes/admin/nodes';
import { index as adminServers } from '@/routes/admin/servers';
import { index as adminSettings } from '@/routes/admin/settings';
import { index as adminUsers } from '@/routes/admin/users';
import {
    console as serverConsole,
    settings as serverSettings,
} from '@/routes/client/servers';
import type { NavItem } from '@/types';

export type SidebarServer = {
    id: number;
    name: string;
    status?: string;
};

export type NavigationContext = 'home' | 'server' | 'admin';

/** A nav item with a stable `id`, so each layout can draw its own icon for it. */
export type AppNavItem = Omit<NavItem, 'items'> & {
    id: string;
    items?: AppNavItem[];
};

export function navigationContextFor(
    url: string,
    isAdmin: boolean,
): NavigationContext {
    if (isAdmin && url.startsWith('/admin')) {
        return 'admin';
    }

    if (url.startsWith('/server/')) {
        return 'server';
    }

    return 'home';
}

function adminItems(): AppNavItem[] {
    return [
        {
            id: 'overview',
            title: 'Overview',
            href: '/admin',
            icon: DashboardIcon,
        },
        {
            id: 'users',
            title: 'Users',
            href: adminUsers.url(),
            icon: UsersIcon,
        },
        {
            id: 'cargo',
            title: 'Cargo',
            href: adminCargo.url(),
            icon: CargoIcon,
        },
        {
            id: 'cargo-bays',
            title: 'Cargo Bays',
            href: adminCargoBays.url(),
            icon: CargoBayIcon,
        },
        {
            id: 'depot',
            title: 'Depot',
            href: adminDepot.url(),
            icon: Package,
        },
        {
            id: 'mounts',
            title: 'Mounts',
            href: '/admin/mounts',
            icon: HardDrive,
        },
        {
            id: 'locations',
            title: 'Locations',
            href: adminLocations.url(),
            icon: LocationsIcon,
        },
        {
            id: 'nodes',
            title: 'Nodes',
            href: adminNodes.url(),
            icon: NodesIcon,
        },
        {
            id: 'servers',
            title: 'Servers',
            href: adminServers.url(),
            icon: ServerIcon,
        },
        {
            id: 'databases',
            title: 'Databases',
            href: adminDatabases.url(),
            icon: DatabasesIcon,
        },
        {
            id: 'activity',
            title: 'Activity',
            href: '/admin/activity',
            icon: AuditLogIcon,
        },
        {
            id: 'api-keys',
            title: 'API Keys',
            href: adminApiKeys.url(),
            icon: KeyRound,
        },
        {
            id: 'settings',
            title: 'Settings',
            href: adminSettings.url(),
            icon: SettingsIcon,
        },
    ];
}

function serverItems(
    serverId: number,
    serverAccess: ServerAccess | null | undefined,
): AppNavItem[] {
    const items: AppNavItem[] = [];

    if (hasServerPermission(serverAccess, 'control.console')) {
        items.push({
            id: 'console',
            title: 'Console',
            href: serverConsole.url(serverId),
            icon: ConsoleIcon,
        });
    }

    if (hasServerPermission(serverAccess, 'file.read')) {
        items.push({
            id: 'files',
            title: 'Files',
            href: `/server/${serverId}/files`,
            icon: FilesIcon,
        });
    }

    const networkingItems: AppNavItem[] = [];

    if (hasServerPermission(serverAccess, 'allocation.read')) {
        networkingItems.push({
            id: 'allocations',
            title: 'Allocations',
            href: `/server/${serverId}/networking/allocations`,
        });
    }

    if (hasServerPermission(serverAccess, 'firewall.read')) {
        networkingItems.push({
            id: 'firewall',
            title: 'Firewall',
            href: `/server/${serverId}/networking/firewall`,
        });
    }

    if (hasServerPermission(serverAccess, 'settings.read')) {
        networkingItems.push({
            id: 'interconnect',
            title: 'Interconnect',
            href: `/server/${serverId}/networking/interconnect`,
        });
    }

    if (networkingItems.length > 0) {
        items.push({
            id: 'networking',
            title: 'Networking',
            icon: NetworkingIcon,
            pinnable: false,
            items: networkingItems,
        });
    }

    if (hasServerPermission(serverAccess, 'backup.read')) {
        items.push({
            id: 'backups',
            title: 'Backups',
            href: `/server/${serverId}/backups`,
            icon: BackupsIcon,
        });
    }

    if (hasServerPermission(serverAccess, 'database.read')) {
        items.push({
            id: 'databases',
            title: 'Databases',
            href: `/server/${serverId}/databases`,
            icon: DatabasesIcon,
        });
    }

    if (!serverAccess || serverAccess.isOwner || serverAccess.isAdmin) {
        items.push({
            id: 'workflows',
            title: 'Workflows',
            href: `/server/${serverId}/workflows`,
            icon: WorkflowsIcon,
        });
    }

    if (
        hasAnyServerPermission(serverAccess, ['user.read']) ||
        serverAccess?.canManageUsers
    ) {
        items.push({
            id: 'server-users',
            title: 'Users',
            href: `/server/${serverId}/users`,
            icon: ServerUsersIcon,
        });
    }

    if (hasServerPermission(serverAccess, 'activity.read')) {
        items.push({
            id: 'server-activity',
            title: 'Activity',
            href: `/server/${serverId}/activity`,
            icon: History,
        });
    }

    if (hasServerPermission(serverAccess, 'settings.read')) {
        items.push({
            id: 'server-settings',
            title: 'Settings',
            href: serverSettings.url(serverId),
            icon: SettingsIcon,
        });
    }

    return items;
}

/** The navigation for the page being shown: admin, a server, or home. */
export function useAppNavigation() {
    const page = usePage();
    const { auth, server, serverSwitcher, serverAccess } =
        page.props as typeof page.props & {
            server?: SidebarServer;
            serverSwitcher?: SidebarServer[];
            serverAccess?: ServerAccess | null;
        };
    const context = navigationContextFor(page.url, auth.user.is_admin);
    const serverId = context === 'server' ? server?.id : undefined;

    const items = useMemo<AppNavItem[]>(() => {
        if (context === 'admin') {
            return adminItems();
        }

        if (serverId) {
            return serverItems(serverId, serverAccess);
        }

        return [
            { id: 'home', title: 'Home', href: home(), icon: DashboardIcon },
        ];
    }, [context, serverId, serverAccess]);

    return {
        context,
        items,
        server: context === 'server' ? server : undefined,
        servers: serverSwitcher ?? [],
        serverAccess,
    };
}
