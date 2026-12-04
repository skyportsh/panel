import {
    faBars,
    faRightFromBracket,
    faServer,
} from '@fortawesome/free-solid-svg-icons';
import { FontAwesomeIcon } from '@fortawesome/react-fontawesome';
import { Link, router, usePage } from '@inertiajs/react';
import { useState } from 'react';
import type { ReactNode } from 'react';
import { Avatar, AvatarFallback, AvatarImage } from '@/components/ui/avatar';
import {
    Tooltip,
    TooltipContent,
    TooltipTrigger,
} from '@/components/ui/tooltip';
import type { AppNavItem } from '@/hooks/use-app-navigation';
import { useCurrentUrl } from '@/hooks/use-current-url';
import { useInitials } from '@/hooks/use-initials';
import { cn } from '@/lib/utils';
import { home, logout } from '@/routes';
import { edit } from '@/routes/profile';
import { LEGACY_ADMIN_ICONS, LEGACY_ADMIN_SECTIONS } from './legacy-icons';

// AdminLTE's measurements, as Pterodactyl's admin area uses them.
const HEADER = 'h-[50px]';
const SIDEBAR_WIDTH = 'w-[230px]';
const headerLink =
    'flex h-[50px] items-center px-[15px] text-sidebar-foreground/80 transition-colors hover:bg-foreground/[0.06] hover:text-sidebar-foreground';

function HeaderTip({
    label,
    children,
}: {
    label: string;
    children: ReactNode;
}) {
    return (
        <Tooltip>
            <TooltipTrigger asChild>{children}</TooltipTrigger>
            <TooltipContent side="bottom">{label}</TooltipContent>
        </Tooltip>
    );
}

/** Pterodactyl's AdminLTE admin area: a fixed header and a sectioned sidebar. */
export function LegacyAdminShell({
    items,
    children,
}: {
    items: AppNavItem[];
    children: ReactNode;
}) {
    const { name, auth } = usePage().props;
    const user = auth.user;
    const getInitials = useInitials();
    const { isCurrentUrl, isCurrentOrParentUrl } = useCurrentUrl();
    const [open, setOpen] = useState(false);
    const byId = new Map(items.map((item) => [item.id, item]));

    const isActive = (item: AppNavItem) =>
        Boolean(
            item.href &&
                (item.id === 'overview'
                    ? isCurrentUrl(item.href)
                    : isCurrentOrParentUrl(item.href)),
        );

    return (
        <div className="flex min-h-svh flex-col">
            <header className={cn('flex shrink-0 bg-sidebar', HEADER)}>
                <Link
                    href="/admin"
                    className={cn(
                        'hidden shrink-0 items-center justify-center border-r border-sidebar-border bg-background/40 text-xl text-sidebar-foreground md:flex',
                        SIDEBAR_WIDTH,
                        HEADER,
                    )}
                >
                    {name}
                </Link>
                <nav className="flex flex-1 items-center justify-between border-b border-sidebar-border">
                    <button
                        type="button"
                        aria-label="Toggle navigation"
                        onClick={() => setOpen((value) => !value)}
                        className={cn(headerLink, 'md:hidden')}
                    >
                        <FontAwesomeIcon icon={faBars} />
                    </button>
                    <span className="md:hidden" />
                    <div className="ml-auto flex items-center">
                        <Link
                            href={edit()}
                            className={cn(headerLink, 'gap-2 text-sm')}
                        >
                            <Avatar className="size-[25px] rounded-full">
                                <AvatarImage
                                    src={user.avatar}
                                    alt={user.name}
                                />
                                <AvatarFallback className="rounded-full bg-foreground/15 text-[0.5625rem] font-semibold text-foreground">
                                    {getInitials(user.name)}
                                </AvatarFallback>
                            </Avatar>
                            <span className="hidden sm:inline">
                                {user.name}
                            </span>
                        </Link>
                        <HeaderTip label="Exit Admin Control">
                            <Link
                                href={home()}
                                aria-label="Exit Admin Control"
                                className={headerLink}
                            >
                                <FontAwesomeIcon icon={faServer} />
                            </Link>
                        </HeaderTip>
                        <HeaderTip label="Sign Out">
                            <Link
                                href={logout()}
                                as="button"
                                aria-label="Sign Out"
                                onClick={() => router.flushAll()}
                                className={headerLink}
                            >
                                <FontAwesomeIcon icon={faRightFromBracket} />
                            </Link>
                        </HeaderTip>
                    </div>
                </nav>
            </header>

            <div className="relative flex flex-1">
                {open ? (
                    <button
                        type="button"
                        aria-label="Close navigation"
                        onClick={() => setOpen(false)}
                        className="fixed inset-0 z-30 bg-black/40 md:hidden"
                    />
                ) : null}
                <aside
                    className={cn(
                        'fixed top-[50px] bottom-0 left-0 z-40 shrink-0 overflow-y-auto bg-sidebar transition-transform duration-300 md:static md:translate-x-0 md:overflow-visible',
                        SIDEBAR_WIDTH,
                        open ? 'translate-x-0' : '-translate-x-full',
                    )}
                >
                    <ul className="pb-4 text-sm md:sticky md:top-0">
                        {LEGACY_ADMIN_SECTIONS.map((section) => {
                            const sectionItems = section.ids
                                .map((id) => byId.get(id))
                                .filter((item): item is AppNavItem =>
                                    Boolean(item),
                                );

                            if (sectionItems.length === 0) {
                                return null;
                            }

                            return (
                                <li key={section.title}>
                                    <div className="bg-background/40 py-2.5 pr-[25px] pl-[15px] text-xs text-muted-foreground uppercase">
                                        {section.title}
                                    </div>
                                    <ul>
                                        {sectionItems.map((item) => {
                                            const active = isActive(item);

                                            return (
                                                <li key={item.id}>
                                                    <Link
                                                        href={item.href ?? '#'}
                                                        prefetch
                                                        cacheFor="30s"
                                                        onClick={() =>
                                                            setOpen(false)
                                                        }
                                                        aria-current={
                                                            active
                                                                ? 'page'
                                                                : undefined
                                                        }
                                                        className={cn(
                                                            'flex items-center border-l-[3px] py-3 pr-[5px] pl-[15px] transition-colors',
                                                            active
                                                                ? 'border-brand bg-background/60 text-sidebar-foreground'
                                                                : 'border-transparent text-muted-foreground hover:border-brand hover:bg-background/60 hover:text-sidebar-foreground',
                                                        )}
                                                    >
                                                        <FontAwesomeIcon
                                                            icon={
                                                                LEGACY_ADMIN_ICONS[
                                                                    item.id
                                                                ]
                                                            }
                                                            className="w-5"
                                                            fixedWidth
                                                        />
                                                        <span className="ml-[5px]">
                                                            {item.title}
                                                        </span>
                                                    </Link>
                                                </li>
                                            );
                                        })}
                                    </ul>
                                </li>
                            );
                        })}
                    </ul>
                </aside>

                <div className="flex min-w-0 flex-1 flex-col">
                    <div className="relative flex-1">{children}</div>
                    <footer className="flex items-center justify-between border-t border-sidebar-border px-[15px] py-[15px] text-xs text-muted-foreground">
                        <span>
                            Copyright &copy; {new Date().getFullYear()} {name}.
                        </span>
                    </footer>
                </div>
            </div>
        </div>
    );
}
