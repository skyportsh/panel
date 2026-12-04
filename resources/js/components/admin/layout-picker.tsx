import { CheckCircleIcon } from '@heroicons/react/20/solid';
import type { ReactNode } from 'react';
import { cn } from '@/lib/utils';

export type PanelLayout = 'sidebar' | 'compact' | 'legacy';

const bar = 'rounded-[2px] bg-foreground/15';

/** The classic inset sidebar. */
function SidebarPreview() {
    return (
        <div className="flex h-full gap-1.5 p-1.5">
            <div className="flex w-1/4 flex-col gap-1 pt-1">
                <div className={cn(bar, 'h-1.5 w-3/4 bg-foreground/30')} />
                <div className={cn(bar, 'mt-1 h-1 w-full')} />
                <div className={cn(bar, 'h-1 w-5/6')} />
                <div className={cn(bar, 'h-1 w-full')} />
                <div className={cn(bar, 'h-1 w-2/3')} />
            </div>
            <div className="flex-1 rounded-[4px] border border-foreground/10 bg-background p-1.5">
                <div className={cn(bar, 'h-1.5 w-1/3')} />
                <div className="mt-1.5 grid grid-cols-3 gap-1">
                    <div className="h-4 rounded-[2px] bg-foreground/[0.07]" />
                    <div className="h-4 rounded-[2px] bg-foreground/[0.07]" />
                    <div className="h-4 rounded-[2px] bg-foreground/[0.07]" />
                </div>
            </div>
        </div>
    );
}

/** The top bar with the compact icon rail. */
function CompactPreview() {
    return (
        <div className="flex h-full flex-col gap-1.5 p-1.5">
            <div className="flex items-center justify-between">
                <div className={cn(bar, 'h-1.5 w-1/5 bg-foreground/30')} />
                <div className={cn(bar, 'h-2 w-1/6')} />
            </div>
            <div className="flex flex-1 gap-1.5">
                <div className="flex flex-col gap-1">
                    <div className="size-2.5 rounded-[3px] border border-foreground/30" />
                    <div className="size-2.5 rounded-[3px] bg-foreground/10" />
                    <div className="size-2.5 rounded-[3px] bg-foreground/10" />
                    <div className="size-2.5 rounded-[3px] bg-foreground/10" />
                </div>
                <div className="flex-1">
                    <div className={cn(bar, 'h-1.5 w-1/3')} />
                    <div className="mt-1.5 grid grid-cols-3 gap-1">
                        <div className="h-4 rounded-[2px] bg-foreground/[0.07]" />
                        <div className="h-4 rounded-[2px] bg-foreground/[0.07]" />
                        <div className="h-4 rounded-[2px] bg-foreground/[0.07]" />
                    </div>
                </div>
            </div>
        </div>
    );
}

/** The Pterodactyl-style navbar, sub-navigation and centred content. */
function LegacyPreview() {
    return (
        <div className="flex h-full flex-col">
            <div className="flex h-3.5 items-center justify-between bg-foreground/10 px-1.5">
                <div className={cn(bar, 'h-1.5 w-1/5 bg-foreground/30')} />
                <div className="flex gap-1">
                    <div className="size-1.5 rounded-full bg-foreground/25" />
                    <div className="size-1.5 rounded-full bg-foreground/25" />
                    <div className="size-1.5 rounded-full bg-foreground/25" />
                </div>
            </div>
            <div className="flex h-3 items-center justify-center gap-1.5 bg-foreground/[0.06]">
                <div className="h-1 w-3 rounded-[1px] bg-brand/70" />
                <div className={cn(bar, 'h-1 w-3')} />
                <div className={cn(bar, 'h-1 w-3')} />
                <div className={cn(bar, 'h-1 w-3')} />
            </div>
            <div className="mx-auto w-3/4 flex-1 pt-1.5">
                <div className="grid grid-cols-3 gap-1">
                    <div className="h-3 rounded-[2px] bg-foreground/[0.07]" />
                    <div className="h-3 rounded-[2px] bg-foreground/[0.07]" />
                    <div className="h-3 rounded-[2px] bg-foreground/[0.07]" />
                </div>
                <div className="mt-1 h-4 rounded-[2px] bg-foreground/[0.07]" />
            </div>
        </div>
    );
}

const LAYOUTS: {
    id: PanelLayout;
    title: string;
    description: string;
    preview: ReactNode;
}[] = [
    {
        id: 'sidebar',
        title: 'Sidebar',
        description: 'The default inset sidebar with full labels.',
        preview: <SidebarPreview />,
    },
    {
        id: 'compact',
        title: 'Compact',
        description: 'A top bar and a slim icon rail for more room.',
        preview: <CompactPreview />,
    },
    {
        id: 'legacy',
        title: 'Legacy',
        description: 'A navbar and tabs, laid out like Pterodactyl.',
        preview: <LegacyPreview />,
    },
];

/** Three preview cards for choosing the panel layout. */
export function LayoutPicker({
    value,
    onChange,
}: {
    value: PanelLayout;
    onChange: (layout: PanelLayout) => void;
}) {
    return (
        <div
            role="radiogroup"
            aria-label="Panel layout"
            className="grid gap-3 sm:grid-cols-3"
        >
            {LAYOUTS.map((layout) => {
                const selected = layout.id === value;

                return (
                    <button
                        key={layout.id}
                        type="button"
                        role="radio"
                        aria-checked={selected}
                        onClick={() => onChange(layout.id)}
                        className={cn(
                            'group relative flex flex-col overflow-hidden rounded-lg border text-left transition-[border-color,box-shadow] duration-200 focus-visible:ring-2 focus-visible:ring-ring/60 focus-visible:outline-none',
                            selected
                                ? 'border-brand/70 shadow-[0_0_0_1px_var(--brand)]'
                                : 'border-sidebar-accent hover:border-foreground/25',
                        )}
                    >
                        <div className="aspect-[16/9] border-b border-sidebar-accent bg-sidebar">
                            {layout.preview}
                        </div>
                        <div className="flex items-start justify-between gap-2 p-3">
                            <div>
                                <p className="text-sm font-medium">
                                    {layout.title}
                                </p>
                                <p className="mt-0.5 text-xs text-muted-foreground">
                                    {layout.description}
                                </p>
                            </div>
                            <CheckCircleIcon
                                className={cn(
                                    'size-5 shrink-0 text-brand transition-opacity duration-200',
                                    selected ? 'opacity-100' : 'opacity-0',
                                )}
                            />
                        </div>
                    </button>
                );
            })}
        </div>
    );
}
