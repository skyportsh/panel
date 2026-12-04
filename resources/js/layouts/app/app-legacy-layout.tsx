import { AnnouncementBanner } from '@/components/announcement-banner';
import { ImpersonationBanner } from '@/components/app-sidebar-header';
import { Breadcrumbs } from '@/components/breadcrumbs';
import { LegacyAdminShell } from '@/components/layout-legacy/legacy-admin-shell';
import {
    LEGACY_CONTAINER,
    LegacyNavbar,
    LegacySubNavigation,
} from '@/components/layout-legacy/legacy-navbar';
import { NodeOfflineOverlay } from '@/components/node-offline-overlay';
import { ServerTransferOverlay } from '@/components/server-transfer-overlay';
import { ThemeInjector } from '@/components/theme-injector';
import { Toaster } from '@/components/ui/sonner';
import { TooltipProvider } from '@/components/ui/tooltip';
import { useAppNavigation } from '@/hooks/use-app-navigation';
import { cn } from '@/lib/utils';
import type { AppLayoutProps } from '@/types';
import { usePage } from '@inertiajs/react';

/**
 * The legacy layout, laid out like Pterodactyl: the admin area gets the AdminLTE header and
 * sectioned sidebar, everything else the client navbar, with server tabs on server pages and
 * content in a 1200px column.
 */
export default function AppLegacyLayout({
    children,
    breadcrumbs = [],
}: AppLayoutProps) {
    const { name } = usePage().props;
    const { context, items } = useAppNavigation();

    if (context === 'admin') {
        return (
            <TooltipProvider delayDuration={150}>
                <ThemeInjector />
                <Toaster />
                <ImpersonationBanner />
                <LegacyAdminShell items={items}>
                    {breadcrumbs.length > 1 ? (
                        <div className="hidden justify-end px-[15px] pt-[15px] text-xs md:flex [&_li]:text-xs">
                            <Breadcrumbs breadcrumbs={breadcrumbs} />
                        </div>
                    ) : null}
                    <AnnouncementBanner />
                    {children}
                </LegacyAdminShell>
            </TooltipProvider>
        );
    }

    return (
        <TooltipProvider delayDuration={150}>
            <div className="flex min-h-svh w-full flex-col bg-background">
                <ThemeInjector />
                <Toaster />
                <ImpersonationBanner />
                <LegacyNavbar />
                {context === 'server' && items.length > 0 ? (
                    <LegacySubNavigation items={items} />
                ) : null}

                <main
                    className={cn(
                        LEGACY_CONTAINER,
                        'relative flex flex-1 flex-col overflow-x-hidden sm:py-4 xl:max-w-[calc(1200px+2rem)]',
                    )}
                >
                    <AnnouncementBanner />
                    {children}
                    <NodeOfflineOverlay />
                    <ServerTransferOverlay />
                </main>

                <footer className={cn(LEGACY_CONTAINER, 'mb-4 px-4')}>
                    <p className="text-center text-xs text-muted-foreground">
                        {name} &copy; {new Date().getFullYear()}
                    </p>
                </footer>
            </div>
        </TooltipProvider>
    );
}
