import { Head, router } from '@inertiajs/react';
import {
    ChevronLeft,
    ChevronRight,
    FolderSync,
    Globe,
    KeyRound,
    Terminal,
} from 'lucide-react';
import type { PaginatedData } from '@/components/admin/data-table';
import Heading from '@/components/heading';
import { Button } from '@/components/ui/button';
import { SlidingTabs } from '@/components/ui/sliding-tabs';
import type { Tab } from '@/components/ui/sliding-tabs';
import {
    Tooltip,
    TooltipContent,
    TooltipTrigger,
} from '@/components/ui/tooltip';
import AppLayout from '@/layouts/app-layout';
import { formatDate, formatRelativeTime } from '@/lib/format';
import { cn } from '@/lib/utils';
import { home } from '@/routes';
import {
    activity as serverActivity,
    console as serverConsole,
} from '@/routes/client/servers';
import type { BreadcrumbItem } from '@/types';

type Source = 'panel' | 'api' | 'console' | 'sftp';

type ActivityEntry = {
    id: number;
    event: string;
    source: Source;
    description: string;
    properties: Record<string, unknown>;
    ip: string | null;
    user: { id: number; name: string; email: string } | null;
    created_at: string | null;
};

type Props = {
    server: { id: number; name: string };
    activity: PaginatedData<ActivityEntry>;
    filters: { source: Source | 'all' };
};

const sourceTabs: Tab[] = [
    { id: 'all', label: 'Everything' },
    { id: 'panel', label: 'Panel' },
    { id: 'console', label: 'Console' },
    { id: 'sftp', label: 'SFTP' },
    { id: 'api', label: 'API' },
];

const sourceIcons: Record<Source, typeof Globe> = {
    panel: Globe,
    api: KeyRound,
    console: Terminal,
    sftp: FolderSync,
};

const sourceLabels: Record<Source, string> = {
    panel: 'Panel',
    api: 'API',
    console: 'Console',
    sftp: 'SFTP',
};

/** A property as text, when it is a string or a number. */
function text(value: unknown): string | null {
    return typeof value === 'string' || typeof value === 'number'
        ? String(value)
        : null;
}

/** The details of an entry worth a glance: a command, a file, a rename. */
function details(entry: ActivityEntry): string[] {
    const properties = entry.properties;
    const lines: string[] = [];

    if (text(properties.command)) {
        lines.push(`$ ${text(properties.command)}`);
    }

    if (text(properties.from) && text(properties.to)) {
        lines.push(`${text(properties.from)} → ${text(properties.to)}`);
    }

    for (const key of ['path', 'file', 'directory']) {
        if (text(properties[key])) {
            lines.push(String(properties[key]));
        }
    }

    if (Array.isArray(properties.files)) {
        const files = properties.files
            .map((file: unknown) => {
                if (typeof file === 'string') {
                    return file;
                }

                const rename = file as { from?: unknown; to?: unknown };

                return text(rename?.from) && text(rename?.to)
                    ? `${text(rename.from)} → ${text(rename.to)}`
                    : null;
            })
            .filter((file): file is string => file !== null);
        lines.push(
            files.length > 3
                ? `${files.slice(0, 3).join(', ')} and ${files.length - 3} more`
                : files.join(', '),
        );
    }

    return lines.filter((line) => line.length > 0);
}

export default function ServerActivity({ server, activity, filters }: Props) {
    const breadcrumbs: BreadcrumbItem[] = [
        { title: 'Home', href: home() },
        { title: server.name, href: serverConsole.url(server.id) },
        { title: 'Activity', href: serverActivity.url(server.id) },
    ];
    const visit = (source: string, page?: number) =>
        router.get(
            serverActivity.url(server.id),
            {
                ...(source !== 'all' ? { source } : {}),
                ...(page && page > 1 ? { page } : {}),
            },
            { preserveScroll: true, preserveState: true },
        );
    const showIp = activity.data.some((entry) => entry.ip);

    return (
        <AppLayout breadcrumbs={breadcrumbs}>
            <Head title={`${server.name} — Activity`} />

            <div className="px-4 py-6">
                <Heading
                    title="Activity"
                    description="What people did on this server, in the panel, the console and over SFTP. Kept for 90 days."
                />

                <div className="space-y-4">
                    <SlidingTabs
                        tabs={sourceTabs}
                        active={filters.source}
                        onChange={(source) => visit(source)}
                    />

                    <div className="overflow-hidden rounded-lg bg-muted/40">
                        <div className="flex items-center gap-3 px-4 py-2.5 text-xs font-medium text-muted-foreground">
                            <span className="flex-1">Event</span>
                            <span className="hidden w-[22%] shrink-0 sm:block">
                                By
                            </span>
                            {showIp && (
                                <span className="hidden w-[14%] shrink-0 md:block">
                                    IP address
                                </span>
                            )}
                            <span className="w-[14%] shrink-0 text-right">
                                When
                            </span>
                        </div>

                        <div className="overflow-hidden rounded-lg border border-border/70 bg-background">
                            {activity.data.length === 0 ? (
                                <p className="px-4 py-10 text-center text-sm text-muted-foreground">
                                    {filters.source === 'all'
                                        ? 'Nothing has happened on this server yet.'
                                        : `No ${sourceLabels[filters.source]} activity yet.`}
                                </p>
                            ) : (
                                <ul className="divide-y divide-border/60">
                                    {activity.data.map((entry) => {
                                        const Icon = sourceIcons[entry.source];
                                        const lines = details(entry);

                                        return (
                                            <li
                                                key={entry.id}
                                                className="flex items-start gap-3 px-4 py-3"
                                            >
                                                <div className="flex min-w-0 flex-1 items-start gap-3">
                                                    <Tooltip>
                                                        <TooltipTrigger asChild>
                                                            <span
                                                                className={cn(
                                                                    'mt-0.5 flex size-7 shrink-0 items-center justify-center rounded-md bg-muted text-muted-foreground',
                                                                )}
                                                            >
                                                                <Icon className="size-3.5" />
                                                            </span>
                                                        </TooltipTrigger>
                                                        <TooltipContent>
                                                            {
                                                                sourceLabels[
                                                                    entry.source
                                                                ]
                                                            }
                                                        </TooltipContent>
                                                    </Tooltip>
                                                    <div className="min-w-0">
                                                        <p className="text-sm font-medium text-foreground">
                                                            {entry.description}
                                                        </p>
                                                        {lines.map((line) => (
                                                            <p
                                                                key={line}
                                                                className="truncate font-mono text-xs text-muted-foreground"
                                                            >
                                                                {line}
                                                            </p>
                                                        ))}
                                                        <p className="text-xs text-muted-foreground sm:hidden">
                                                            {entry.user?.name ??
                                                                'System'}
                                                        </p>
                                                    </div>
                                                </div>
                                                <div className="hidden w-[22%] shrink-0 sm:block">
                                                    <p className="truncate text-sm text-foreground">
                                                        {entry.user?.name ??
                                                            'System'}
                                                    </p>
                                                    {entry.user && (
                                                        <p className="truncate text-xs text-muted-foreground">
                                                            {entry.user.email}
                                                        </p>
                                                    )}
                                                </div>
                                                {showIp && (
                                                    <span className="hidden w-[14%] shrink-0 truncate font-mono text-xs text-muted-foreground md:block">
                                                        {entry.ip ?? '—'}
                                                    </span>
                                                )}
                                                <Tooltip>
                                                    <TooltipTrigger asChild>
                                                        <span className="w-[14%] shrink-0 text-right text-xs text-muted-foreground">
                                                            {formatRelativeTime(
                                                                entry.created_at,
                                                            )}
                                                        </span>
                                                    </TooltipTrigger>
                                                    <TooltipContent>
                                                        {formatDate(
                                                            entry.created_at,
                                                            true,
                                                        )}
                                                    </TooltipContent>
                                                </Tooltip>
                                            </li>
                                        );
                                    })}
                                </ul>
                            )}
                        </div>
                    </div>

                    {activity.last_page > 1 && (
                        <div className="flex items-center justify-between">
                            <p className="text-xs text-muted-foreground">
                                {activity.from}–{activity.to} of{' '}
                                {activity.total}
                            </p>
                            <div className="flex gap-2">
                                <Button
                                    variant="outline"
                                    size="sm"
                                    disabled={activity.current_page <= 1}
                                    onClick={() =>
                                        visit(
                                            filters.source,
                                            activity.current_page - 1,
                                        )
                                    }
                                >
                                    <ChevronLeft className="size-4" />
                                    Newer
                                </Button>
                                <Button
                                    variant="outline"
                                    size="sm"
                                    disabled={
                                        activity.current_page >=
                                        activity.last_page
                                    }
                                    onClick={() =>
                                        visit(
                                            filters.source,
                                            activity.current_page + 1,
                                        )
                                    }
                                >
                                    Older
                                    <ChevronRight className="size-4" />
                                </Button>
                            </div>
                        </div>
                    )}
                </div>
            </div>
        </AppLayout>
    );
}
