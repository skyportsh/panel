/**
 * Layout v2 nav icons: Heroicons outline. Home and the admin overview keep the panel's own
 * dashboard icon.
 */
import {
    ArchiveBoxIcon,
    BoltIcon,
    BuildingStorefrontIcon,
    CircleStackIcon,
    ClipboardDocumentListIcon,
    ClockIcon,
    Cog6ToothIcon,
    CommandLineIcon,
    CpuChipIcon,
    CubeIcon,
    FolderIcon,
    GlobeAltIcon,
    KeyIcon,
    LinkIcon,
    MapPinIcon,
    ServerStackIcon,
    Square3Stack3DIcon,
    UserGroupIcon,
    UsersIcon,
} from '@heroicons/react/24/outline';
import type { ComponentType, SVGProps } from 'react';
import DashboardIcon from '@/components/dashboard-icon';

export type NavIcon = ComponentType<SVGProps<SVGSVGElement>>;

/** The icon for each navigation item id from `useAppNavigation`. */
export const NAV_ICONS: Record<string, NavIcon> = {
    home: DashboardIcon,
    overview: DashboardIcon,
    users: UsersIcon,
    cargo: CubeIcon,
    'cargo-bays': Square3Stack3DIcon,
    depot: BuildingStorefrontIcon,
    mounts: LinkIcon,
    locations: MapPinIcon,
    nodes: CpuChipIcon,
    servers: ServerStackIcon,
    databases: CircleStackIcon,
    activity: ClipboardDocumentListIcon,
    'api-keys': KeyIcon,
    settings: Cog6ToothIcon,
    console: CommandLineIcon,
    files: FolderIcon,
    networking: GlobeAltIcon,
    backups: ArchiveBoxIcon,
    workflows: BoltIcon,
    'server-users': UserGroupIcon,
    'server-settings': Cog6ToothIcon,
    'server-activity': ClockIcon,
};
