import { Head, Link, router } from '@inertiajs/react';
import { ChevronLeft } from 'lucide-react';
import type { ReactNode } from 'react';
import { useEffect, useState } from 'react';
import { SlidingTabs } from '@/components/ui/sliding-tabs';
import type { Tab } from '@/components/ui/sliding-tabs';
import AppLayout from '@/layouts/app-layout';
import { cn } from '@/lib/utils';
import type { BreadcrumbItem } from '@/types';

/**
 * The page of one admin record (a user, node, server…): a header with the record's identity and
 * actions, and tabs whose choice lives in the URL (`?tab=`), so a tab can be linked to and survives
 * a reload.
 */
export function RecordPage({
    title,
    subtitle,
    leading,
    badges,
    actions,
    back,
    breadcrumbs,
    tabs,
    tab,
    overlays,
    children,
}: {
    title: string;
    subtitle?: ReactNode;
    leading?: ReactNode;
    badges?: ReactNode;
    actions?: ReactNode;
    back: { href: string; label: string };
    breadcrumbs: BreadcrumbItem[];
    tabs: Tab[];
    tab: string;
    overlays?: ReactNode;
    children: (tab: string) => ReactNode;
}) {
    const [active, setActive] = useState(tab);

    useEffect(() => setActive(tab), [tab]);

    const changeTab = (next: string) => {
        setActive(next);
        const url = new URL(window.location.href);
        if (next === tabs[0]?.id) {
            url.searchParams.delete('tab');
        } else {
            url.searchParams.set('tab', next);
        }
        router.get(
            url.pathname + url.search,
            {},
            {
                only: ['tab'],
                preserveState: true,
                preserveScroll: true,
                replace: true,
            },
        );
    };

    return (
        <AppLayout breadcrumbs={breadcrumbs}>
            <Head title={`Admin — ${title}`} />

            <div className="px-4 py-6">
                <Link
                    href={back.href}
                    className="inline-flex items-center gap-1 text-xs text-muted-foreground transition-colors hover:text-foreground"
                >
                    <ChevronLeft className="size-3.5" />
                    {back.label}
                </Link>

                <div className="mt-3 flex flex-wrap items-center gap-4">
                    {leading}
                    <div className="min-w-0 flex-1">
                        <div className="flex flex-wrap items-center gap-2">
                            <h1 className="truncate text-lg font-semibold text-foreground">
                                {title}
                            </h1>
                            {badges}
                        </div>
                        {subtitle && (
                            <div className="truncate text-sm text-muted-foreground">
                                {subtitle}
                            </div>
                        )}
                    </div>
                    {actions && (
                        <div className="flex shrink-0 items-center gap-2">
                            {actions}
                        </div>
                    )}
                </div>

                <div className="mt-6">
                    <SlidingTabs
                        tabs={tabs}
                        active={active}
                        onChange={changeTab}
                    />
                </div>

                <div className="mt-6">{children(active)}</div>
            </div>
            {overlays}
        </AppLayout>
    );
}

/** A titled card on a record page, in the admin's table style. */
export function RecordSection({
    title,
    description,
    actions,
    children,
    className,
}: {
    title: string;
    description?: string;
    actions?: ReactNode;
    children: ReactNode;
    className?: string;
}) {
    return (
        <section
            className={cn(
                'flex flex-col overflow-hidden rounded-lg bg-muted/40',
                className,
            )}
        >
            <div className="flex items-center justify-between gap-4 px-4 py-2.5">
                <div className="min-w-0">
                    <h2 className="text-xs font-medium text-muted-foreground">
                        {title}
                    </h2>
                </div>
                {actions}
            </div>
            <div className="flex-1 rounded-lg border border-border/70 bg-background p-5">
                {description && (
                    <p className="mb-4 text-sm text-muted-foreground">
                        {description}
                    </p>
                )}
                {children}
            </div>
        </section>
    );
}

/** Label/value rows, as a record's details. */
export function DetailList({
    items,
}: {
    items: { label: string; value: ReactNode }[];
}) {
    return (
        <dl className="divide-y divide-border/60">
            {items.map(({ label, value }) => (
                <div
                    key={label}
                    className="flex items-center justify-between gap-4 py-2.5 first:pt-0 last:pb-0"
                >
                    <dt className="text-sm text-muted-foreground">{label}</dt>
                    <dd className="min-w-0 truncate text-right text-sm font-medium text-foreground">
                        {value}
                    </dd>
                </div>
            ))}
        </dl>
    );
}

/** A row of the danger zone: what an action does, and its button. */
export function ActionRow({
    title,
    description,
    children,
}: {
    title: string;
    description: string;
    children: ReactNode;
}) {
    return (
        <div className="flex items-center justify-between gap-4 py-3 first:pt-0 last:pb-0">
            <div className="min-w-0 flex-1">
                <p className="text-sm font-medium text-foreground">{title}</p>
                <p className="text-sm text-muted-foreground">{description}</p>
            </div>
            <div className="shrink-0">{children}</div>
        </div>
    );
}
