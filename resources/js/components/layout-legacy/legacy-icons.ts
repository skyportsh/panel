/**
 * Legacy layout icons: the Font Awesome solid icons Pterodactyl uses, matched to our nav ids.
 */
import type { IconDefinition } from '@fortawesome/fontawesome-svg-core';
import {
    faDatabase,
    faEgg,
    faGamepad,
    faGlobe,
    faHouse,
    faList,
    faMagicWandSparkles,
    faServer,
    faSitemap,
    faTableCellsLarge,
    faUsers,
    faWarehouse,
    faWrench,
} from '@fortawesome/free-solid-svg-icons';

/** Admin sidebar icons, as in Pterodactyl's admin area. */
export const LEGACY_ADMIN_ICONS: Record<string, IconDefinition> = {
    overview: faHouse,
    settings: faWrench,
    'api-keys': faGamepad,
    activity: faList,
    databases: faDatabase,
    locations: faGlobe,
    nodes: faSitemap,
    servers: faServer,
    users: faUsers,
    'cargo-bays': faTableCellsLarge,
    depot: faWarehouse,
    cargo: faEgg,
    mounts: faMagicWandSparkles,
};

/** Pterodactyl's admin sidebar sections; ids not listed here are left out. */
export const LEGACY_ADMIN_SECTIONS: { title: string; ids: string[] }[] = [
    {
        title: 'Basic Administration',
        ids: ['overview', 'settings', 'api-keys', 'activity'],
    },
    {
        title: 'Management',
        ids: ['databases', 'locations', 'nodes', 'servers', 'users'],
    },
    { title: 'Service Management', ids: ['mounts', 'cargo-bays', 'cargo', 'depot'] },
];

/** Pterodactyl's server tab order, using our item ids. */
export const LEGACY_SERVER_ORDER = [
    'console',
    'files',
    'databases',
    'workflows',
    'server-users',
    'backups',
    'allocations',
    'firewall',
    'interconnect',
    'server-settings',
    'server-activity',
];
