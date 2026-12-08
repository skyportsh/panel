import { Head, router } from '@inertiajs/react';
import {
    ChevronDown,
    ChevronLeft,
    ChevronRight,
    Cpu,
    Download,
    FileJson,
    FileSpreadsheet,
    FolderSync,
    Globe,
    KeyRound,
    RotateCcw,
    Search,
    Terminal,
    X,
} from 'lucide-react';
import { useEffect, useRef, useState } from 'react';
import type { PaginatedData } from '@/components/admin/data-table';
import Heading from '@/components/heading';
import { Button } from '@/components/ui/button';
import {
    DropdownMenu,
    DropdownMenuContent,
    DropdownMenuItem,
    DropdownMenuTrigger,
} from '@/components/ui/dropdown-menu';
import { Input } from '@/components/ui/input';
import {
    Select,
    SelectContent,
    SelectItem,
    SelectTrigger,
    SelectValue,
} from '@/components/ui/select';
import { SlidingTabs } from '@/components/ui/sliding-tabs';
import type { Tab } from '@/components/ui/sliding-tabs';
import {
    Tooltip,
    TooltipContent,
    TooltipTrigger,
} from '@/components/ui/tooltip';
import AppLayout from '@/layouts/app-layout';
import { formatBytes, formatDate, formatRelativeTime } from '@/lib/format';
import { cn } from '@/lib/utils';
import { home } from '@/routes';
import {
    activity as serverActivity,
    console as serverConsole,
} from '@/routes/client/servers';
import { exportMethod as exportServerActivity } from '@/routes/client/servers/activity';
import type { BreadcrumbItem } from '@/types';

type Source = 'panel' | 'api' | 'console' | 'sftp' | 'system';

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

type ActivityFilters = {
    source: Source | 'all';
    search: string;
    actor: string;
    event: string;
    range: string;
    from: string;
    to: string;
};

type FilterOptions = {
    actors: Array<{ value: string; label: string; email?: string | null }>;
    events: Array<{ value: string; label: string }>;
};

type Props = {
    server: { id: number; name: string };
    activity: PaginatedData<ActivityEntry>;
    filters: ActivityFilters;
    filterOptions: FilterOptions;
    canSeeIp: boolean;
};

const ALL_VALUE = '__all__';

const sourceTabs: Tab[] = [
    { id: 'all', label: 'Everything' },
    { id: 'panel', label: 'Panel' },
    { id: 'console', label: 'Console' },
    { id: 'sftp', label: 'SFTP' },
    { id: 'api', label: 'API' },
    { id: 'system', label: 'System' },
];

const sourceIcons: Record<Source, typeof Globe> = {
    panel: Globe,
    api: KeyRound,
    console: Terminal,
    sftp: FolderSync,
    system: Cpu,
};

const sourceLabels: Record<Source, string> = {
    panel: 'Panel',
    api: 'API',
    console: 'Console',
    sftp: 'SFTP',
    system: 'System',
};

const dateRangeOptions = [
    { value: ALL_VALUE, label: 'All time' },
    { value: '24h', label: 'Last 24h' },
    { value: '7d', label: 'Last 7 days' },
    { value: '30d', label: 'Last 30 days' },
    { value: '90d', label: 'Last 90 days' },
    { value: 'custom', label: 'Custom' },
] as const;

/** A property as text, when it is a string or a number. */
function text(value: unknown): string | null {
    if (typeof value === 'string') {
        return value.length > 0 ? value : null;
    }

    if (typeof value === 'number' && Number.isFinite(value)) {
        return String(value);
    }

    return null;
}

/** A property as a finite non-negative number. */
function numberValue(value: unknown): number | null {
    if (typeof value === 'number' && Number.isFinite(value) && value >= 0) {
        return value;
    }

    return null;
}

/** The details of an entry worth a glance: a command, a file, a rename, or daemon metadata. */
function details(entry: ActivityEntry): string[] {
    const properties = entry.properties ?? {};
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
        if (files.length > 0) {
            lines.push(
                files.length > 3
                    ? `${files.slice(0, 3).join(', ')} and ${files.length - 3} more`
                    : files.join(', '),
            );
        }
    }

    const exitParts: string[] = [];
    if (text(properties.exit_code)) {
        exitParts.push(`exit code ${text(properties.exit_code)}`);
    }
    if (text(properties.signal)) {
        exitParts.push(`signal ${text(properties.signal)}`);
    }
    if (properties.oom_killed === true) {
        exitParts.push('OOM killed');
    }
    if (exitParts.length > 0) {
        lines.push(exitParts.join(' · '));
    }

    if (text(properties.workflow_name)) {
        lines.push(`Workflow: ${text(properties.workflow_name)}`);
    } else if (text(properties.workflow_id)) {
        lines.push(`Workflow #${text(properties.workflow_id)}`);
    }

    const backupParts: string[] = [];
    if (text(properties.name)) {
        backupParts.push(text(properties.name)!);
    }
    if (text(properties.backup_uuid)) {
        backupParts.push(text(properties.backup_uuid)!);
    }
    const bytes = numberValue(properties.bytes);
    if (bytes !== null) {
        backupParts.push(formatBytes(bytes));
    }
    if (backupParts.length > 0) {
        lines.push(backupParts.join(' · '));
    }

    const reason = text(properties.reason) ?? text(properties.error);
    if (reason) {
        lines.push(`Reason: ${reason}`);
    }

    return lines.filter((line) => line.length > 0);
}

function buildQueryParams(
    filters: ActivityFilters,
    page?: number,
): Record<string, string | number> {
    const params: Record<string, string | number> = {};

    if (filters.source && filters.source !== 'all') {
        params.source = filters.source;
    }

    const trimmedSearch = filters.search.trim();
    if (trimmedSearch.length > 0) {
        params.search = trimmedSearch;
    }

    if (filters.actor) {
        params.actor = filters.actor;
    }

    if (filters.event) {
        params.event = filters.event;
    }

    if (filters.range) {
        params.range = filters.range;
        if (filters.range === 'custom') {
            if (filters.from) {
                params.from = filters.from;
            }
            if (filters.to) {
                params.to = filters.to;
            }
        }
    }

    if (page && page > 1) {
        params.page = page;
    }

    return params;
}

export default function ServerActivity({
    server,
    activity,
    filters,
    filterOptions,
    canSeeIp,
}: Props) {
    const [search, setSearch] = useState(filters.search);
    const [prevFilterSearch, setPrevFilterSearch] = useState(filters.search);
    const debounceRef = useRef<ReturnType<typeof setTimeout> | null>(null);

    if (filters.search !== prevFilterSearch) {
        setPrevFilterSearch(filters.search);
        setSearch(filters.search);
    }

    useEffect(() => {
        return () => {
            if (debounceRef.current) {
                clearTimeout(debounceRef.current);
            }
        };
    }, []);

    const breadcrumbs: BreadcrumbItem[] = [
        { title: 'Home', href: home() },
        { title: server.name, href: serverConsole.url(server.id) },
        { title: 'Activity', href: serverActivity.url(server.id) },
    ];

    const cancelPendingSearch = () => {
        if (debounceRef.current) {
            clearTimeout(debounceRef.current);
            debounceRef.current = null;
        }
    };

    const visit = (next: Partial<ActivityFilters>, page?: number) => {
        cancelPendingSearch();
        const merged: ActivityFilters = {
            ...filters,
            search,
            ...next,
        };
        if (merged.range !== 'custom') {
            merged.from = '';
            merged.to = '';
        }

        router.get(
            serverActivity.url(server.id),
            buildQueryParams(merged, page),
            {
                preserveScroll: true,
                preserveState: true,
                replace: true,
            },
        );
    };

    const handleSearchChange = (value: string) => {
        setSearch(value);
        cancelPendingSearch();
        debounceRef.current = setTimeout(() => {
            debounceRef.current = null;
            const merged: ActivityFilters = {
                ...filters,
                search: value,
            };
            router.get(
                serverActivity.url(server.id),
                buildQueryParams(merged),
                {
                    preserveScroll: true,
                    preserveState: true,
                    replace: true,
                },
            );
        }, 300);
    };

    const handleClearSearch = () => {
        setSearch('');
        visit({ search: '' });
    };

    const handleReset = () => {
        cancelPendingSearch();
        setSearch('');
        router.get(
            serverActivity.url(server.id),
            {},
            {
                preserveScroll: true,
                preserveState: true,
                replace: true,
            },
        );
    };

    const hasActiveFilters =
        filters.source !== 'all' ||
        search.trim().length > 0 ||
        filters.search.length > 0 ||
        filters.actor.length > 0 ||
        filters.event.length > 0 ||
        filters.range.length > 0 ||
        filters.from.length > 0 ||
        filters.to.length > 0;

    const exportHref = (format: 'csv' | 'json') =>
        exportServerActivity.url(server.id, {
            query: {
                ...buildQueryParams({ ...filters, search }),
                format,
            },
        });

    const showIp = canSeeIp && activity.data.some((entry) => entry.ip);

    return (
        <AppLayout breadcrumbs={breadcrumbs}>
            <Head title={`${server.name} — Activity`} />

            <div className="px-4 py-6">
                <div className="mb-8 flex flex-col gap-4 sm:flex-row sm:items-start sm:justify-between">
                    <Heading
                        title="Activity"
                        description="What happened on this server across the panel, console, SFTP, API, and system events. Kept for 90 days."
                        variant="small"
                    />
                    <DropdownMenu>
                        <DropdownMenuTrigger asChild>
                            <Button
                                variant="outline"
                                size="sm"
                                className="shrink-0 self-start"
                            >
                                <Download className="size-3.5" />
                                Export
                                <ChevronDown className="size-3.5 text-muted-foreground" />
                            </Button>
                        </DropdownMenuTrigger>
                        <DropdownMenuContent align="end">
                            <DropdownMenuItem asChild>
                                <a href={exportHref('csv')} download>
                                    <FileSpreadsheet className="size-4" />
                                    Export CSV
                                </a>
                            </DropdownMenuItem>
                            <DropdownMenuItem asChild>
                                <a href={exportHref('json')} download>
                                    <FileJson className="size-4" />
                                    Export JSON
                                </a>
                            </DropdownMenuItem>
                        </DropdownMenuContent>
                    </DropdownMenu>
                </div>

                <div className="space-y-4">
                    <SlidingTabs
                        tabs={sourceTabs}
                        active={filters.source}
                        onChange={(source) =>
                            visit({ source: source as Source | 'all' })
                        }
                    />

                    <div className="flex flex-wrap items-center gap-2">
                        <div className="relative min-w-56 flex-1 sm:max-w-xs">
                            <Search className="pointer-events-none absolute top-1/2 left-2.5 size-3.5 -translate-y-1/2 text-muted-foreground" />
                            <Input
                                value={search}
                                onChange={(e) =>
                                    handleSearchChange(e.target.value)
                                }
                                placeholder={
                                    canSeeIp
                                        ? 'Search events, commands, paths, users, IPs...'
                                        : 'Search events, commands, paths, users...'
                                }
                                aria-label="Search activity"
                                className="h-8 pr-7 pl-8 text-xs md:text-xs"
                            />
                            {search.length > 0 && (
                                <button
                                    type="button"
                                    onClick={handleClearSearch}
                                    aria-label="Clear search"
                                    className="absolute top-1/2 right-2 -translate-y-1/2 rounded-xs text-muted-foreground transition-colors hover:text-foreground"
                                >
                                    <X className="size-3.5" />
                                </button>
                            )}
                        </div>

                        <Select
                            value={filters.actor || ALL_VALUE}
                            onValueChange={(value) =>
                                visit({
                                    actor: value === ALL_VALUE ? '' : value,
                                })
                            }
                        >
                            <SelectTrigger
                                size="sm"
                                className="w-40 justify-between gap-2 text-xs"
                                aria-label="Filter by actor"
                            >
                                <SelectValue placeholder="All actors" />
                                <ChevronDown className="size-3.5 shrink-0 text-muted-foreground" />
                            </SelectTrigger>
                            <SelectContent>
                                <SelectItem value={ALL_VALUE}>
                                    All actors
                                </SelectItem>
                                {filterOptions.actors.map((actor) => (
                                    <SelectItem
                                        key={actor.value}
                                        value={actor.value}
                                    >
                                        {actor.label}
                                    </SelectItem>
                                ))}
                            </SelectContent>
                        </Select>

                        <Select
                            value={filters.event || ALL_VALUE}
                            onValueChange={(value) =>
                                visit({
                                    event: value === ALL_VALUE ? '' : value,
                                })
                            }
                        >
                            <SelectTrigger
                                size="sm"
                                className="w-44 justify-between gap-2 text-xs"
                                aria-label="Filter by event"
                            >
                                <SelectValue placeholder="All events" />
                                <ChevronDown className="size-3.5 shrink-0 text-muted-foreground" />
                            </SelectTrigger>
                            <SelectContent>
                                <SelectItem value={ALL_VALUE}>
                                    All events
                                </SelectItem>
                                {filterOptions.events.map((eventOption) => (
                                    <SelectItem
                                        key={eventOption.value}
                                        value={eventOption.value}
                                    >
                                        {eventOption.label}
                                    </SelectItem>
                                ))}
                            </SelectContent>
                        </Select>

                        <Select
                            value={filters.range || ALL_VALUE}
                            onValueChange={(value) =>
                                visit({
                                    range: value === ALL_VALUE ? '' : value,
                                })
                            }
                        >
                            <SelectTrigger
                                size="sm"
                                className="w-36 justify-between gap-2 text-xs"
                                aria-label="Filter by date range"
                            >
                                <SelectValue placeholder="All time" />
                                <ChevronDown className="size-3.5 shrink-0 text-muted-foreground" />
                            </SelectTrigger>
                            <SelectContent>
                                {dateRangeOptions.map((option) => (
                                    <SelectItem
                                        key={option.value}
                                        value={option.value}
                                    >
                                        {option.label}
                                    </SelectItem>
                                ))}
                            </SelectContent>
                        </Select>

                        {filters.range === 'custom' && (
                            <div className="flex items-center gap-1.5">
                                <Input
                                    type="date"
                                    value={filters.from}
                                    onChange={(e) =>
                                        visit({
                                            range: 'custom',
                                            from: e.target.value,
                                        })
                                    }
                                    aria-label="From date"
                                    className="h-8 w-auto text-xs md:text-xs"
                                />
                                <span className="text-xs text-muted-foreground">
                                    –
                                </span>
                                <Input
                                    type="date"
                                    value={filters.to}
                                    onChange={(e) =>
                                        visit({
                                            range: 'custom',
                                            to: e.target.value,
                                        })
                                    }
                                    aria-label="To date"
                                    className="h-8 w-auto text-xs md:text-xs"
                                />
                            </div>
                        )}

                        {hasActiveFilters && (
                            <Button
                                type="button"
                                variant="ghost"
                                size="sm"
                                onClick={handleReset}
                                className="h-8 px-2.5 text-xs text-muted-foreground hover:text-foreground"
                            >
                                <RotateCcw className="size-3.5" />
                                Reset
                            </Button>
                        )}
                    </div>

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
                                    {hasActiveFilters
                                        ? 'No activity matches the current filters.'
                                        : 'Nothing has happened on this server yet.'}
                                </p>
                            ) : (
                                <ul className="divide-y divide-border/60">
                                    {activity.data.map((entry) => {
                                        const Icon =
                                            sourceIcons[entry.source] ?? Cpu;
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
                                                            {sourceLabels[
                                                                entry.source
                                                            ] ?? entry.source}
                                                        </TooltipContent>
                                                    </Tooltip>
                                                    <div className="min-w-0">
                                                        <p className="text-sm font-medium text-foreground">
                                                            {entry.description}
                                                        </p>
                                                        {lines.map(
                                                            (line, index) => (
                                                                <p
                                                                    key={`${index}-${line}`}
                                                                    className="truncate font-mono text-xs text-muted-foreground"
                                                                >
                                                                    {line}
                                                                </p>
                                                            ),
                                                        )}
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
                                        visit({}, activity.current_page - 1)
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
                                        visit({}, activity.current_page + 1)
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
