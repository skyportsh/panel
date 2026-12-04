import {
    faGears,
    faLayerGroup,
    faRightFromBracket,
} from '@fortawesome/free-solid-svg-icons';
import { FontAwesomeIcon } from '@fortawesome/react-fontawesome';
import { Link, router, usePage } from '@inertiajs/react';
import type { ReactNode } from 'react';
import { Avatar, AvatarFallback, AvatarImage } from '@/components/ui/avatar';
import {
    Tooltip,
    TooltipContent,
    TooltipTrigger,
} from '@/components/ui/tooltip';
import { useCurrentUrl } from '@/hooks/use-current-url';
import { useInitials } from '@/hooks/use-initials';
import type { AppNavItem } from '@/hooks/use-app-navigation';
import { cn } from '@/lib/utils';
import { home, logout } from '@/routes';
import { dashboard as adminDashboard } from '@/routes/admin';
import { edit } from '@/routes/profile';
import { LEGACY_SERVER_ORDER } from './legacy-icons';

/** Pterodactyl's content width. */
export const LEGACY_CONTAINER = 'mx-auto w-full max-w-[1200px]';

// Pterodactyl's RightNavigation links: full-height, px-6, an underline in the accent colour.
const rightLink =
    'flex h-full cursor-pointer items-center px-6 text-muted-foreground no-underline transition-all duration-150 hover:bg-background hover:text-foreground hover:shadow-[inset_0_-2px_var(--brand)] focus-visible:outline-none';
const rightLinkActive = 'text-foreground shadow-[inset_0_-2px_var(--brand)]';

function NavTip({ label, children }: { label: string; children: ReactNode }) {
    return (
        <Tooltip>
            <TooltipTrigger asChild>{children}</TooltipTrigger>
            <TooltipContent side="bottom">{label}</TooltipContent>
        </Tooltip>
    );
}

/** The top navigation bar from Pterodactyl's client area. */
export function LegacyNavbar() {
    const { name, auth } = usePage().props;
    const user = auth.user;
    const getInitials = useInitials();
    const { isCurrentUrl, isCurrentOrParentUrl } = useCurrentUrl();

    return (
        <div className="w-full overflow-x-auto bg-sidebar shadow-md">
            <div
                className={cn(LEGACY_CONTAINER, 'flex h-[3.5rem] items-center')}
            >
                <div className="flex-1">
                    <Link
                        href={home()}
                        className="px-4 text-2xl text-sidebar-foreground/85 no-underline transition-colors duration-150 hover:text-sidebar-foreground"
                    >
                        {name}
                    </Link>
                </div>
                <div className="flex h-full items-center justify-center">
                    <NavTip label="Dashboard">
                        <Link
                            href={home()}
                            aria-label="Dashboard"
                            className={cn(
                                rightLink,
                                isCurrentUrl(home()) && rightLinkActive,
                            )}
                        >
                            <FontAwesomeIcon icon={faLayerGroup} />
                        </Link>
                    </NavTip>
                    {user.is_admin ? (
                        <NavTip label="Admin">
                            <Link
                                href={adminDashboard.url()}
                                aria-label="Admin"
                                className={rightLink}
                            >
                                <FontAwesomeIcon icon={faGears} />
                            </Link>
                        </NavTip>
                    ) : null}
                    <NavTip label="Account Settings">
                        <Link
                            href={edit()}
                            aria-label="Account Settings"
                            className={cn(
                                rightLink,
                                isCurrentOrParentUrl('/settings') &&
                                    rightLinkActive,
                            )}
                        >
                            <Avatar className="size-5 rounded-full">
                                <AvatarImage
                                    src={user.avatar}
                                    alt={user.name}
                                />
                                <AvatarFallback className="rounded-full bg-foreground/15 text-[0.5rem] font-semibold text-foreground">
                                    {getInitials(user.name)}
                                </AvatarFallback>
                            </Avatar>
                        </Link>
                    </NavTip>
                    <NavTip label="Sign Out">
                        <Link
                            href={logout()}
                            as="button"
                            aria-label="Sign Out"
                            onClick={() => router.flushAll()}
                            className={rightLink}
                        >
                            <FontAwesomeIcon icon={faRightFromBracket} />
                        </Link>
                    </NavTip>
                </div>
            </div>
        </div>
    );
}

/** Server tabs in Pterodactyl's order, with the networking pages as tabs of their own. */
function legacyServerTabs(items: AppNavItem[]): AppNavItem[] {
    const flat = items.flatMap((item) =>
        item.items?.length
            ? item.items.map((child) =>
                  child.id === 'allocations'
                      ? { ...child, title: 'Network' }
                      : child,
              )
            : [item],
    );
    const rank = (id: string) => {
        const index = LEGACY_SERVER_ORDER.indexOf(id);

        return index === -1 ? LEGACY_SERVER_ORDER.length : index;
    };

    return flat.toSorted((a, b) => rank(a.id) - rank(b.id));
}

/** The server sub-navigation bar from Pterodactyl's client area. */
export function LegacySubNavigation({ items }: { items: AppNavItem[] }) {
    const { isCurrentOrParentUrl } = useCurrentUrl();

    return (
        <div className="w-full overflow-x-auto bg-muted shadow">
            <div
                className={cn(
                    LEGACY_CONTAINER,
                    'flex items-center px-2 text-sm',
                )}
            >
                {legacyServerTabs(items).map((item, index) => {
                    const active = Boolean(
                        item.href && isCurrentOrParentUrl(item.href),
                    );

                    return (
                        <Link
                            key={item.id}
                            href={item.href ?? '#'}
                            prefetch
                            cacheFor="30s"
                            aria-current={active ? 'page' : undefined}
                            className={cn(
                                'inline-block px-4 py-3 whitespace-nowrap text-muted-foreground no-underline transition-all duration-150 hover:text-foreground',
                                index > 0 && 'ml-2',
                                active &&
                                    'text-foreground shadow-[inset_0_-2px_var(--brand)]',
                            )}
                        >
                            {item.title}
                        </Link>
                    );
                })}
            </div>
        </div>
    );
}
