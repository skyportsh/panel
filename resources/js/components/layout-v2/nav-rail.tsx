import { CheckIcon, ChevronRightIcon } from '@heroicons/react/20/solid';
import { Link } from '@inertiajs/react';
import { useLayoutEffect, useRef, useState } from 'react';
import {
    DropdownMenu,
    DropdownMenuContent,
    DropdownMenuItem,
    DropdownMenuLabel,
    DropdownMenuSeparator,
    DropdownMenuTrigger,
} from '@/components/ui/dropdown-menu';
import type { AppNavItem, NavigationContext } from '@/hooks/use-app-navigation';
import { useCurrentUrl } from '@/hooks/use-current-url';
import { useIsMobile } from '@/hooks/use-mobile';
import { cn } from '@/lib/utils';
import { NAV_ICONS } from './nav-icons';

type Highlight = { x: number; y: number; width: number; height: number };

/** Where the highlight sat on the previous page, so it can slide from there. */
const STORAGE_KEY = 'v2-rail-highlight';

function readStoredHighlight(context: NavigationContext): Highlight | null {
    try {
        const stored = JSON.parse(
            window.sessionStorage.getItem(STORAGE_KEY) ?? 'null',
        ) as (Highlight & { context: string }) | null;

        return stored?.context === context ? stored : null;
    } catch {
        return null;
    }
}

function storeHighlight(context: NavigationContext, highlight: Highlight) {
    try {
        window.sessionStorage.setItem(
            STORAGE_KEY,
            JSON.stringify({ ...highlight, context }),
        );
    } catch {
        // Storage can be unavailable (private mode); the highlight just won't slide.
    }
}

function measureTile(tile: HTMLElement | null | undefined): Highlight | null {
    return tile
        ? {
              x: tile.offsetLeft,
              y: tile.offsetTop,
              width: tile.offsetWidth,
              height: tile.offsetHeight,
          }
        : null;
}

/** Rail labels where the full title is too long for a tile. */
const RAIL_LABELS: Record<string, string> = {
    'cargo-bays': 'Bays',
    networking: 'Network',
};

// Square tiles; the sliding highlight marks the active one. Short screens get smaller tiles so
// the admin rail fits.
const tileClass =
    'v2-squircle-sm group/tile relative z-10 flex shrink-0 flex-col items-center justify-center gap-1 px-0.5 outline-none transition-colors duration-300 focus-visible:ring-2 focus-visible:ring-ring/60 ' +
    'size-16 md:[@media(max-height:780px)]:size-[3.75rem] md:[@media(max-height:780px)]:gap-[0.1875rem]';

function tileTone(active: boolean): string {
    return active
        ? 'text-foreground'
        : 'text-muted-foreground hover:text-foreground';
}

function TileContent({
    item,
    hasChildren,
}: {
    item: AppNavItem;
    hasChildren?: boolean;
}) {
    const Icon = NAV_ICONS[item.id] ?? null;

    return (
        <>
            {Icon ? (
                <Icon className="size-6 md:[@media(max-height:780px)]:size-[1.375rem]" />
            ) : null}
            <span className="flex max-w-full items-center text-[0.6875rem] leading-none md:[@media(max-height:780px)]:text-[0.625rem] font-medium tracking-tight">
                <span className="truncate">
                    {RAIL_LABELS[item.id] ?? item.title}
                </span>
                {hasChildren ? (
                    <ChevronRightIcon className="-mr-1 size-3 shrink-0 opacity-60" />
                ) : null}
            </span>
        </>
    );
}

/** The compact side rail: a column of squircle tiles on desktop, a floating bar on phones. */
export function NavRail({
    items,
    context,
}: {
    items: AppNavItem[];
    context: NavigationContext;
}) {
    const { isCurrentUrl, isCurrentOrParentUrl } = useCurrentUrl();
    const isMobile = useIsMobile();
    const containerRef = useRef<HTMLDivElement>(null);
    const tileRefs = useRef(new Map<string, HTMLElement>());
    const [highlight, setHighlight] = useState<Highlight | null>(null);
    const [animate, setAnimate] = useState(false);
    const [overflowing, setOverflowing] = useState(false);

    const isActive = (item: AppNavItem): boolean => {
        if (item.items?.length) {
            return item.items.some(
                (child) => child.href && isCurrentOrParentUrl(child.href),
            );
        }

        if (!item.href) {
            return false;
        }

        // The admin overview matches exactly; the rest also own their sub-pages.
        return item.id === 'overview'
            ? isCurrentUrl(item.href)
            : isCurrentOrParentUrl(item.href);
    };

    const activeId = items.find(isActive)?.id ?? null;

    // Every page mounts a fresh rail, so start the highlight where the last page left it and
    // slide it to the active tile, as the classic sidebar does.
    useLayoutEffect(() => {
        const target = measureTile(
            activeId ? tileRefs.current.get(activeId) : null,
        );

        if (!target) {
            setHighlight(null);

            return;
        }

        setAnimate(false);
        setHighlight(readStoredHighlight(context) ?? target);
        storeHighlight(context, target);

        let second = 0;
        const first = requestAnimationFrame(() => {
            second = requestAnimationFrame(() => {
                setAnimate(true);
                setHighlight(target);
            });
        });

        return () => {
            cancelAnimationFrame(first);
            cancelAnimationFrame(second);
        };
    }, [activeId, context, items]);

    useLayoutEffect(() => {
        const update = () => {
            const container = containerRef.current;

            setOverflowing(
                Boolean(
                    container &&
                        (container.scrollHeight > container.clientHeight + 1 ||
                            container.scrollWidth > container.clientWidth + 1),
                ),
            );
        };
        const resize = () => {
            update();

            const target = measureTile(
                activeId ? tileRefs.current.get(activeId) : null,
            );

            if (target) {
                setHighlight(target);
                storeHighlight(context, target);
            }
        };

        update();
        window.addEventListener('resize', resize);

        return () => window.removeEventListener('resize', resize);
    }, [activeId, context, items]);

    const registerTile = (id: string) => (element: HTMLElement | null) => {
        if (element) {
            tileRefs.current.set(id, element);
        } else {
            tileRefs.current.delete(id);
        }
    };

    return (
        <nav
            aria-label="Main"
            className="fixed inset-x-3 bottom-3 z-30 md:sticky md:inset-x-auto md:top-14 md:bottom-auto md:self-start"
        >
            <div
                ref={containerRef}
                className={cn(
                    'relative flex gap-0.5 overflow-x-auto p-0.5 md:max-h-[calc(100svh-4.5rem)] md:flex-col md:overflow-x-visible md:overflow-y-auto [scrollbar-width:none]',
                    overflowing &&
                        '[mask-image:linear-gradient(to_right,black_calc(100%-2rem),transparent)] md:[mask-image:linear-gradient(to_bottom,black_calc(100%-1.5rem),transparent)]',
                )}
            >
                <span
                    aria-hidden="true"
                    className={cn(
                        'v2-tile v2-squircle-sm pointer-events-none absolute top-0 left-0 z-0 will-change-transform',
                        animate && 'v2-rail-highlight',
                        highlight ? 'opacity-100' : 'opacity-0',
                    )}
                    style={
                        highlight
                            ? {
                                  width: highlight.width,
                                  height: highlight.height,
                                  transform: `translate(${highlight.x}px, ${highlight.y}px)`,
                              }
                            : undefined
                    }
                />

                {items.map((item) => {
                    const active = item.id === activeId;

                    if (item.items?.length) {
                        return (
                            <DropdownMenu key={item.id}>
                                <DropdownMenuTrigger asChild>
                                    <button
                                        type="button"
                                        ref={registerTile(item.id)}
                                        data-active={active}
                                        className={cn(
                                            tileClass,
                                            tileTone(active),
                                            'data-[state=open]:text-foreground',
                                        )}
                                    >
                                        <TileContent item={item} hasChildren />
                                    </button>
                                </DropdownMenuTrigger>
                                <DropdownMenuContent
                                    side={isMobile ? 'top' : 'right'}
                                    align="start"
                                    sideOffset={12}
                                    className="w-52 rounded-xl p-1.5"
                                >
                                    <DropdownMenuLabel className="px-2 py-1 text-xs font-medium text-muted-foreground">
                                        {item.title}
                                    </DropdownMenuLabel>
                                    <DropdownMenuSeparator className="my-1" />
                                    {item.items.map((child) => {
                                        const childActive = Boolean(
                                            child.href &&
                                                isCurrentOrParentUrl(
                                                    child.href,
                                                ),
                                        );

                                        return (
                                            <DropdownMenuItem
                                                key={child.id}
                                                asChild
                                                className="cursor-pointer rounded-lg px-2.5 py-2"
                                            >
                                                <Link
                                                    href={child.href ?? '#'}
                                                    prefetch
                                                    cacheFor="30s"
                                                    className="flex w-full items-center justify-between"
                                                >
                                                    <span
                                                        className={cn(
                                                            childActive &&
                                                                'font-medium',
                                                        )}
                                                    >
                                                        {child.title}
                                                    </span>
                                                    {childActive ? (
                                                        <CheckIcon className="size-4 text-brand" />
                                                    ) : null}
                                                </Link>
                                            </DropdownMenuItem>
                                        );
                                    })}
                                </DropdownMenuContent>
                            </DropdownMenu>
                        );
                    }

                    return (
                        <Link
                            key={item.id}
                            ref={registerTile(item.id)}
                            href={item.href ?? '#'}
                            prefetch
                            cacheFor="30s"
                            data-active={active}
                            aria-current={active ? 'page' : undefined}
                            className={cn(tileClass, tileTone(active))}
                        >
                            <TileContent item={item} />
                        </Link>
                    );
                })}
            </div>
        </nav>
    );
}
