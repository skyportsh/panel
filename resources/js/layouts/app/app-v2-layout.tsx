import { AnnouncementBanner } from '@/components/announcement-banner';
import { ImpersonationBanner } from '@/components/app-sidebar-header';
import { Breadcrumbs } from '@/components/breadcrumbs';
import { NavRail } from '@/components/layout-v2/nav-rail';
import { TopNav } from '@/components/layout-v2/top-nav';
import { NodeOfflineOverlay } from '@/components/node-offline-overlay';
import { ServerTransferOverlay } from '@/components/server-transfer-overlay';
import { ThemeInjector } from '@/components/theme-injector';
import { Toaster } from '@/components/ui/sonner';
import { useAppNavigation } from '@/hooks/use-app-navigation';
import { cn } from '@/lib/utils';
import type { AppLayoutProps } from '@/types';

/**
 * The experimental v2 layout: no inset shell, a transparent top bar with the brand and the
 * user, and a compact side rail in the admin area and on server pages. Home and the account
 * pages have nothing to navigate between, so they get no rail.
 */
export default function AppV2Layout({
    children,
    breadcrumbs = [],
}: AppLayoutProps) {
    const { context, items } = useAppNavigation();
    const showRail = context !== 'home' && items.length > 0;

    return (
        <div className="flex min-h-svh w-full flex-col bg-background">
            <ThemeInjector />
            <Toaster />
            <ImpersonationBanner />
            <TopNav />

            <div
                className={cn(
                    'flex w-full flex-1 gap-4 px-3 md:px-4 md:pb-8',
                    showRail ? 'pb-24' : 'pb-8',
                )}
            >
                {showRail ? <NavRail items={items} context={context} /> : null}

                <main className="relative flex min-w-0 flex-1 flex-col overflow-x-hidden">
                    {breadcrumbs.length > 1 ? (
                        <div className="hidden px-4 pt-1 text-xs md:block [&_li]:text-xs">
                            <Breadcrumbs breadcrumbs={breadcrumbs} />
                        </div>
                    ) : null}
                    <AnnouncementBanner />
                    {children}
                    <NodeOfflineOverlay />
                    <ServerTransferOverlay />
                </main>
            </div>
        </div>
    );
}
