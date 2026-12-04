import { Link, usePage } from '@inertiajs/react';
import {
    Check,
    ChevronsUpDown,
    Ellipsis,
    Play,
    RotateCw,
    Square,
    X,
} from 'lucide-react';
import { useMemo, useRef } from 'react';
import { NavMain } from '@/components/nav-main';
import { NavUser } from '@/components/nav-user';
import ServerStatusIndicator from '@/components/server-status-indicator';
import {
    DropdownMenu,
    DropdownMenuContent,
    DropdownMenuItem,
    DropdownMenuLabel,
    DropdownMenuSeparator,
    DropdownMenuTrigger,
} from '@/components/ui/dropdown-menu';
import { PlaceholderPattern } from '@/components/ui/placeholder-pattern';
import {
    Sidebar,
    SidebarContent,
    SidebarFooter,
    SidebarHeader,
    SidebarMenu,
    SidebarMenuButton,
    SidebarMenuItem,
} from '@/components/ui/sidebar';
import {
    type NavigationContext,
    type SidebarServer,
    useAppNavigation,
} from '@/hooks/use-app-navigation';
import { useServerPower } from '@/hooks/use-server-power';
import type { ServerAccess } from '@/lib/server-permissions';
import { cn } from '@/lib/utils';
import { home } from '@/routes';
import { index as adminServers } from '@/routes/admin/servers';
import { console as serverConsole } from '@/routes/client/servers';

const SERVER_PAGE_PATTERN =
    /^\/server\/\d+\/(files|settings|networking|users|backups|databases)(?:[/?].*)?$/u;

export function serverHrefForPage(
    currentUrl: string,
    serverId: number,
): string {
    if (SERVER_PAGE_PATTERN.test(currentUrl)) {
        return currentUrl.replace(/^\/server\/\d+/u, `/server/${serverId}`);
    }

    return serverConsole.url(serverId);
}

function ServerSidebarCard({
    currentUrl,
    server,
    servers,
    serverAccess,
}: {
    currentUrl: string;
    server: SidebarServer;
    servers: SidebarServer[];
    serverAccess?: ServerAccess | null;
}) {
    const {
        runtimeState,
        availability,
        allowed,
        hasAnyPower,
        submittingAction,
        sendPowerSignal,
    } = useServerPower(server, serverAccess);
    const canStart = allowed.start;
    const canRestart = allowed.restart;
    const canStop = allowed.stop;
    const canKill = allowed.kill;

    const allServersSorted = useMemo(() => {
        const list = [...servers];
        if (!list.some((s) => s.id === server.id)) {
            list.push(server);
        }
        return list.toSorted((left, right) =>
            left.name.localeCompare(right.name),
        );
    }, [server, servers]);

    return (
        <div className="px-2 pb-3 group-data-[collapsible=icon]:hidden">
            <div className="relative flex items-center justify-between rounded-xl border border-sidebar-border/70 bg-sidebar-accent/30 p-1 transition-colors hover:bg-sidebar-accent/50">
                <PlaceholderPattern
                    patternSize={6}
                    className="pointer-events-none absolute inset-0 size-full stroke-sidebar-foreground/35 opacity-[0.12]"
                />

                <DropdownMenu>
                    <DropdownMenuTrigger asChild>
                        <button
                            type="button"
                            className="relative flex min-w-0 flex-1 items-center gap-2 rounded-lg px-2 py-1 text-left transition-colors hover:bg-sidebar-accent/80 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-sidebar-ring"
                            aria-label="Switch server"
                        >
                            <span className="truncate text-sm font-semibold text-sidebar-foreground">
                                {server.name}
                            </span>
                            <ServerStatusIndicator
                                status={runtimeState}
                                className="h-3.5 w-3.5 shrink-0"
                                bare
                            />
                            <ChevronsUpDown className="ml-auto h-3.5 w-3.5 shrink-0 text-sidebar-foreground/50" />
                        </button>
                    </DropdownMenuTrigger>
                    <DropdownMenuContent
                        align="start"
                        side="bottom"
                        sideOffset={6}
                        className="w-60 rounded-xl p-1.5 shadow-xl"
                    >
                        <DropdownMenuLabel className="px-2 py-1 text-xs font-semibold uppercase tracking-wider text-sidebar-foreground/50">
                            Servers ({allServersSorted.length})
                        </DropdownMenuLabel>
                        <DropdownMenuSeparator className="my-1" />
                        <div className="max-h-64 space-y-0.5 overflow-y-auto">
                            {allServersSorted.map((candidate) => {
                                const isCurrent = candidate.id === server.id;
                                return (
                                    <DropdownMenuItem
                                        key={candidate.id}
                                        asChild
                                        className="cursor-pointer rounded-lg px-2.5 py-2"
                                    >
                                        <Link
                                            href={serverHrefForPage(
                                                currentUrl,
                                                candidate.id,
                                            )}
                                            prefetch
                                            cacheFor="30s"
                                            className="flex w-full items-center gap-2.5"
                                        >
                                            <ServerStatusIndicator
                                                status={
                                                    candidate.status ??
                                                    'offline'
                                                }
                                                className="h-3.5 w-3.5 shrink-0"
                                                bare
                                            />
                                            <span
                                                className={cn(
                                                    'flex-1 truncate text-sm font-medium',
                                                    isCurrent
                                                        ? 'font-semibold text-sidebar-foreground'
                                                        : 'text-sidebar-foreground/80',
                                                )}
                                            >
                                                {candidate.name}
                                            </span>
                                            {isCurrent && (
                                                <Check className="h-4 w-4 shrink-0 text-primary" />
                                            )}
                                        </Link>
                                    </DropdownMenuItem>
                                );
                            })}
                        </div>
                    </DropdownMenuContent>
                </DropdownMenu>

                {hasAnyPower && (
                    <DropdownMenu>
                        <DropdownMenuTrigger asChild>
                            <button
                                type="button"
                                className="relative flex h-7 w-7 shrink-0 items-center justify-center rounded-md text-sidebar-foreground/70 transition-colors hover:bg-sidebar-accent hover:text-sidebar-accent-foreground focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-sidebar-ring"
                                aria-label="Open server power actions"
                            >
                                <Ellipsis className="h-4 w-4" />
                            </button>
                        </DropdownMenuTrigger>
                        <DropdownMenuContent
                            align="end"
                            side="bottom"
                            sideOffset={6}
                            className="w-44 rounded-xl p-1"
                        >
                            {canStart && (
                                <DropdownMenuItem
                                    className="cursor-pointer rounded-lg"
                                    disabled={
                                        !availability.start ||
                                        submittingAction !== null
                                    }
                                    onSelect={() =>
                                        void sendPowerSignal('start')
                                    }
                                >
                                    <Play className="h-4 w-4" />
                                    Start
                                </DropdownMenuItem>
                            )}
                            {canRestart && (
                                <DropdownMenuItem
                                    className="cursor-pointer rounded-lg"
                                    disabled={
                                        !availability.restart ||
                                        submittingAction !== null
                                    }
                                    onSelect={() =>
                                        void sendPowerSignal('restart')
                                    }
                                >
                                    <RotateCw className="h-4 w-4" />
                                    Restart
                                </DropdownMenuItem>
                            )}
                            {canStop && (
                                <DropdownMenuItem
                                    className="cursor-pointer rounded-lg"
                                    disabled={
                                        !availability.stop ||
                                        submittingAction !== null
                                    }
                                    onSelect={() =>
                                        void sendPowerSignal('stop')
                                    }
                                >
                                    <Square className="h-4 w-4" />
                                    Stop
                                </DropdownMenuItem>
                            )}
                            {canKill && (
                                <DropdownMenuItem
                                    className="cursor-pointer rounded-lg"
                                    variant="destructive"
                                    disabled={
                                        !availability.kill ||
                                        submittingAction !== null
                                    }
                                    onSelect={() =>
                                        void sendPowerSignal('kill')
                                    }
                                >
                                    <X className="h-4 w-4" />
                                    Kill
                                </DropdownMenuItem>
                            )}
                        </DropdownMenuContent>
                    </DropdownMenu>
                )}
            </div>
        </div>
    );
}

const contextDepth: Record<NavigationContext, number> = {
    home: 0,
    admin: 1,
    server: 1,
};

export function AppSidebar() {
    const page = usePage();
    const { auth, name } = page.props;
    const {
        context: currentContext,
        items: mainNavItems,
        server,
        servers: availableServers,
        serverAccess,
    } = useAppNavigation();
    const isAdminSidebar = currentContext === 'admin';
    const isServerSidebar = page.url.startsWith('/server/');

    const prevContextRef = useRef<NavigationContext>(currentContext);
    const slideKeyRef = useRef(0);
    const slideClassRef = useRef('');

    if (prevContextRef.current !== currentContext) {
        const prev = prevContextRef.current;
        const prevDepth = contextDepth[prev];
        const nextDepth = contextDepth[currentContext];

        let direction: 'left' | 'right' = 'right';

        if (nextDepth < prevDepth) {
            direction = 'left';
        } else if (nextDepth === prevDepth && prev === 'server') {
            direction = 'left';
        }

        prevContextRef.current = currentContext;
        slideKeyRef.current += 1;
        slideClassRef.current =
            direction === 'right'
                ? 'animate-slide-in-right'
                : 'animate-slide-in-left';
    }

    return (
        <Sidebar collapsible="icon" variant="inset">
            <SidebarHeader>
                <SidebarMenu>
                    <SidebarMenuItem>
                        <SidebarMenuButton size="lg" asChild>
                            <Link
                                href={home()}
                                prefetch
                                cacheFor="1m"
                                className="group/brand"
                            >
                                <div className="relative flex h-8 w-full items-center overflow-hidden group-data-[collapsible=icon]:justify-center">
                                    <span
                                        className={cn(
                                            'text-lg font-semibold tracking-tight transition-opacity duration-200 group-data-[collapsible=icon]:hidden',
                                            isAdminSidebar &&
                                                'group-hover/brand:opacity-0',
                                        )}
                                    >
                                        {name}
                                    </span>
                                    {isAdminSidebar ? (
                                        <span className="absolute text-sm font-medium text-sidebar-foreground/70 opacity-0 transition-opacity duration-200 group-hover/brand:opacity-100 group-data-[collapsible=icon]:hidden">
                                            &larr; Back to dashboard
                                        </span>
                                    ) : null}
                                    <img
                                        src="https://i.ibb.co/qL4qgHB4/ETHER-2026-04-04-T141225-676.png"
                                        className="absolute h-7 w-7 rounded object-contain opacity-0 invert transition-all duration-300 ease-[cubic-bezier(0.22,1,0.36,1)] group-data-[collapsible=icon]:scale-100 group-data-[collapsible=icon]:opacity-100 group-data-[state=expanded]:scale-90 dark:invert-0"
                                    />
                                </div>
                            </Link>
                        </SidebarMenuButton>
                    </SidebarMenuItem>
                </SidebarMenu>
            </SidebarHeader>

            <SidebarContent className="!overflow-x-clip">
                <div
                    key={slideKeyRef.current}
                    className={cn('flex flex-col', slideClassRef.current)}
                >
                    {isServerSidebar && server ? (
                        <ServerSidebarCard
                            currentUrl={page.url}
                            server={server}
                            servers={availableServers}
                            serverAccess={serverAccess}
                        />
                    ) : null}

                    <NavMain
                        items={mainNavItems}
                        label={
                            isAdminSidebar
                                ? 'Admin'
                                : isServerSidebar
                                  ? 'Server'
                                  : 'Platform'
                        }
                    />
                </div>
            </SidebarContent>

            <SidebarFooter>
                {isServerSidebar && server && auth.user.is_admin && (
                    <div className="px-2 group-data-[collapsible=icon]:hidden">
                        <Link
                            href={adminServers.url({
                                query: { search: server.name },
                            })}
                            className="relative flex items-center justify-between overflow-hidden rounded-lg border border-sidebar-border/70 bg-transparent px-3 py-2 text-xs font-medium text-sidebar-foreground/70 transition-all duration-150 hover:bg-sidebar-accent hover:text-sidebar-accent-foreground active:scale-95 active:border-brand/30 active:bg-brand/8 active:text-brand"
                        >
                            <PlaceholderPattern
                                patternSize={5}
                                className="pointer-events-none absolute inset-0 size-full stroke-sidebar-foreground/35 opacity-[0.08]"
                            />
                            <span className="relative">
                                Open in admin panel
                            </span>
                            <svg
                                className="relative h-3.5 w-3.5"
                                viewBox="0 0 24 24"
                                strokeWidth="1.5"
                                fill="none"
                                xmlns="http://www.w3.org/2000/svg"
                            >
                                <path
                                    d="M6 19L19 6M19 6V18.48M19 6H6.52"
                                    stroke="currentColor"
                                    strokeWidth="1.5"
                                    strokeLinecap="round"
                                    strokeLinejoin="round"
                                />
                            </svg>
                        </Link>
                    </div>
                )}
                <NavUser />
            </SidebarFooter>
        </Sidebar>
    );
}
