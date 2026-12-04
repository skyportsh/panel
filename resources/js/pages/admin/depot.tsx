import { Link, router, useForm } from '@inertiajs/react';
import {
    ArrowRight,
    Bone,
    Box,
    CheckCircle2,
    ChevronDown,
    ChevronRight,
    Crosshair,
    Cuboid,
    Download,
    Droplet,
    ExternalLink,
    Flame,
    Gem,
    Hammer,
    Headphones,
    Leaf,
    Mic,
    Network,
    Package,
    Puzzle,
    RefreshCw,
    Shield,
    Terminal,
    Trash2,
    Wrench,
} from 'lucide-react';
import { Fragment, useMemo, useState } from 'react';
import type { ComponentType } from 'react';
import { ConfirmDeleteDialog } from '@/components/admin/data-table';
import {
    DetailList,
    RecordPage,
    RecordSection,
} from '@/components/admin/record-page';
import { Button, buttonVariants } from '@/components/ui/button';
import {
    Dialog,
    DialogContent,
    DialogDescription,
    DialogTitle,
} from '@/components/ui/dialog';
import { Input } from '@/components/ui/input';
import { PlaceholderPattern } from '@/components/ui/placeholder-pattern';
import { SlidingTabs } from '@/components/ui/sliding-tabs';
import type { Tab } from '@/components/ui/sliding-tabs';
import { toast } from '@/components/ui/sonner';
import { Spinner } from '@/components/ui/spinner';
import { formatDate, formatRelativeTime } from '@/lib/format';
import { index as adminCargo, show as showCargo } from '@/routes/admin/cargo';
import {
    destroy as depotDestroy,
    index as depotIndex,
    install as depotInstall,
    refresh as depotRefresh,
    settings as depotSettings,
    update as depotUpdate,
    updateAll as depotUpdateAll,
} from '@/routes/admin/depot';

type DepotCategory = {
    key: string;
    label: string;
    description: string;
};

type ChangelogEntry = {
    version: number;
    date: string;
    changes: string[];
};

type DepotItem = {
    key: string;
    category: string;
    icon: string;
    name: string;
    author: string;
    description: string;
    slug: string;
    version: number;
    changelog: ChangelogEntry[];
    docker_images: Record<string, string>;
    docker_image_count: number;
    variable_count: number;
    update_available: boolean;
    pending_changes: ChangelogEntry[];
    installed: { id: number; name: string; version: number } | null;
};

type ImageBuild = {
    tag: string;
    digest: string;
    built_at: string;
    commit: string;
    changes: string[];
};

type DepotImage = {
    id: string;
    image: string;
    platforms: string[];
    builds: ImageBuild[];
    used_by: { key: string; name: string }[];
};

type HistoryEntry = {
    id: number;
    cargo_id: number | null;
    cargo_name: string;
    depot_key: string;
    action: 'installed' | 'updated';
    from_version: number | null;
    to_version: number;
    changes: ChangelogEntry[];
    user: { id: number; name: string } | null;
    created_at: string | null;
};

type DepotSource = {
    kind: 'built-in' | 'fetched';
    index_url: string;
    default_index_url: string;
    source_url: string;
    commit: string | null;
    generated_at: string | null;
    fetched_at: string | null;
    checked_at: string | null;
    error: string | null;
};

type Props = {
    source: DepotSource;
    categories: DepotCategory[];
    items: DepotItem[];
    images: DepotImage[];
    history: HistoryEntry[];
    tab: string;
};

const DEPOT_ICONS: Record<string, ComponentType<{ className?: string }>> = {
    cube: Cuboid,
    leaf: Leaf,
    hammer: Hammer,
    flame: Flame,
    puzzle: Puzzle,
    network: Network,
    crosshair: Crosshair,
    gem: Gem,
    terminal: Terminal,
    box: Box,
    droplet: Droplet,
    bone: Bone,
    shield: Shield,
    wrench: Wrench,
    mic: Mic,
    headphones: Headphones,
};

function depotIcon(name: string): ComponentType<{ className?: string }> {
    return DEPOT_ICONS[name] ?? Box;
}

function showErrors(errors: Record<string, string>) {
    Object.values(errors).forEach((message) => toast.error(message));
}

function showFlash(page: { props: { flash?: { success?: string | null } } }) {
    const message = page.props.flash?.success;
    if (message) {
        toast.success(message);
    }
}

function shortDigest(digest: string): string {
    return digest.replace(/^sha256:/, '').slice(0, 12);
}

function commitUrl(source: DepotSource, commit: string): string {
    return `${source.source_url.replace(/\/$/, '')}/commit/${commit}`;
}

function VersionBadge({ version }: { version: number }) {
    return (
        <span className="rounded-full bg-muted px-2 py-0.5 font-mono text-[11px] font-medium text-muted-foreground">
            v{version}
        </span>
    );
}

function Changelog({ entries }: { entries: ChangelogEntry[] }) {
    return (
        <ol className="space-y-3">
            {entries.map((entry) => (
                <li key={entry.version}>
                    <div className="flex items-center gap-2">
                        <VersionBadge version={entry.version} />
                        <span className="text-xs text-muted-foreground">
                            {formatDate(entry.date)}
                        </span>
                    </div>
                    <ul className="mt-1.5 list-disc space-y-0.5 pl-5 text-sm text-foreground">
                        {entry.changes.map((change) => (
                            <li key={change}>{change}</li>
                        ))}
                    </ul>
                </li>
            ))}
        </ol>
    );
}

function DepotCard({
    item,
    busy,
    onInstall,
    onRemove,
    onUpdate,
    onChangelog,
}: {
    item: DepotItem;
    busy: boolean;
    onInstall: (item: DepotItem) => void;
    onRemove: (item: DepotItem) => void;
    onUpdate: (item: DepotItem) => void;
    onChangelog: (item: DepotItem) => void;
}) {
    const Icon = depotIcon(item.icon);

    return (
        <div className="group relative flex items-center gap-3 rounded-xl border border-border/70 bg-muted/20 px-1 py-1">
            <div className="relative flex h-14 w-14 shrink-0 items-center justify-center overflow-hidden rounded-lg bg-background text-muted-foreground shadow-xs ring-1 ring-border/60">
                <PlaceholderPattern
                    patternSize={4}
                    className="pointer-events-none absolute inset-0 size-full stroke-current opacity-[0.12]"
                />
                <Icon className="relative h-4 w-4" />
            </div>
            <div className="min-w-0 flex-1 pl-2">
                <div className="flex items-center gap-2">
                    <p className="truncate text-sm font-medium text-foreground">
                        {item.name}
                    </p>
                    {item.installed && !item.update_available ? (
                        <span className="inline-flex shrink-0 items-center gap-1 rounded-full bg-primary/10 px-2 py-0.5 text-[11px] font-medium text-primary">
                            <CheckCircle2 className="h-2.5 w-2.5 fill-current" />
                            Installed
                        </span>
                    ) : null}
                </div>
                <p className="truncate text-xs text-muted-foreground">
                    {item.description}
                </p>
                <p className="mt-0.5 truncate text-[11px] text-muted-foreground/80">
                    <button
                        type="button"
                        className={
                            item.update_available
                                ? 'cursor-pointer font-mono font-medium text-amber-600 hover:underline dark:text-amber-400'
                                : 'cursor-pointer font-mono hover:text-foreground hover:underline'
                        }
                        title="Changelog"
                        onClick={() => onChangelog(item)}
                    >
                        {item.update_available && item.installed
                            ? `v${item.installed.version} → v${item.version}`
                            : `v${item.version}`}
                    </button>{' '}
                    · {item.docker_image_count} images · {item.variable_count}{' '}
                    variables · {item.author}
                </p>
            </div>
            <div className="flex items-center gap-1 pr-2">
                {item.installed && item.update_available ? (
                    <Button
                        variant="outline"
                        size="icon"
                        className="h-8 w-8 cursor-pointer text-amber-600 dark:text-amber-400"
                        aria-label={`Update to v${item.version}`}
                        title={`Update to v${item.version}`}
                        disabled={busy}
                        onClick={() => onUpdate(item)}
                    >
                        {busy ? (
                            <Spinner />
                        ) : (
                            <RefreshCw className="h-3.5 w-3.5" />
                        )}
                    </Button>
                ) : null}
                {item.installed ? (
                    <Button
                        variant="ghost"
                        size="icon"
                        className="h-8 w-8 cursor-pointer text-muted-foreground hover:text-destructive"
                        disabled={busy}
                        aria-label={`Remove ${item.name}`}
                        onClick={() => onRemove(item)}
                    >
                        {busy && !item.update_available ? (
                            <Spinner />
                        ) : (
                            <Trash2 className="h-3.5 w-3.5" />
                        )}
                    </Button>
                ) : (
                    <Button
                        size="sm"
                        className="h-8 cursor-pointer"
                        disabled={busy}
                        onClick={() => onInstall(item)}
                    >
                        {busy ? (
                            <Spinner />
                        ) : (
                            <Download className="h-3.5 w-3.5" />
                        )}
                        Install
                    </Button>
                )}
            </div>
        </div>
    );
}

function CatalogTab({
    categories,
    items,
    busyKey,
    onInstall,
    onRemove,
    onUpdate,
    onChangelog,
}: {
    categories: DepotCategory[];
    items: DepotItem[];
    busyKey: string | null;
    onInstall: (item: DepotItem) => void;
    onRemove: (item: DepotItem) => void;
    onUpdate: (item: DepotItem) => void;
    onChangelog: (item: DepotItem) => void;
}) {
    const [category, setCategory] = useState('all');
    const [search, setSearch] = useState('');
    const tabs: Tab[] = [
        { id: 'all', label: 'All' },
        ...categories.map((entry) => ({ id: entry.key, label: entry.label })),
    ];

    const filtered = useMemo(() => {
        const term = search.trim().toLowerCase();
        return items.filter(
            (item) =>
                (category === 'all' || item.category === category) &&
                (term === '' ||
                    item.name.toLowerCase().includes(term) ||
                    item.description.toLowerCase().includes(term) ||
                    item.author.toLowerCase().includes(term)),
        );
    }, [items, category, search]);

    return (
        <div className="space-y-4">
            <div className="flex flex-col gap-4 sm:flex-row sm:items-center sm:justify-between">
                <SlidingTabs
                    tabs={tabs}
                    active={category}
                    onChange={setCategory}
                />
                <Input
                    value={search}
                    onChange={(event) => setSearch(event.target.value)}
                    placeholder="Search depot…"
                    className="sm:max-w-xs"
                />
            </div>
            {filtered.length > 0 ? (
                <div className="grid gap-3 sm:grid-cols-2 xl:grid-cols-3">
                    {filtered.map((item) => (
                        <DepotCard
                            key={item.key}
                            item={item}
                            busy={busyKey === item.key}
                            onInstall={onInstall}
                            onRemove={onRemove}
                            onUpdate={onUpdate}
                            onChangelog={onChangelog}
                        />
                    ))}
                </div>
            ) : (
                <div className="rounded-xl border border-dashed border-sidebar-border/70 px-4 py-10 text-center text-xs text-muted-foreground dark:border-sidebar-border">
                    No depot entries match your filters.
                </div>
            )}
        </div>
    );
}

function SourceSection({ source }: { source: DepotSource }) {
    const form = useForm({
        index_url:
            source.index_url === source.default_index_url
                ? ''
                : source.index_url,
    });

    return (
        <RecordSection
            title="Index"
            description="The depot publishes an index of every entry's version and changelog and each image's build history. The panel checks it every hour."
        >
            <DetailList
                items={[
                    {
                        label: 'Catalog in use',
                        value:
                            source.kind === 'fetched'
                                ? 'Fetched from the depot'
                                : 'Built into the panel (no index fetched yet)',
                    },
                    {
                        label: 'Depot commit',
                        value: source.commit ? (
                            <a
                                href={commitUrl(source, source.commit)}
                                target="_blank"
                                rel="noopener noreferrer"
                                className="font-mono text-xs hover:underline"
                            >
                                {source.commit.slice(0, 7)}
                            </a>
                        ) : (
                            '—'
                        ),
                    },
                    {
                        label: 'Published',
                        value: source.generated_at
                            ? formatDate(source.generated_at, true)
                            : '—',
                    },
                    {
                        label: 'Last checked',
                        value: source.checked_at
                            ? formatRelativeTime(source.checked_at)
                            : 'Never',
                    },
                ]}
            />
            {source.error ? (
                <p className="mt-3 rounded-lg bg-destructive/10 px-3 py-2 text-xs text-destructive">
                    The last check failed: {source.error}
                </p>
            ) : null}
            <form
                className="mt-4 flex flex-col gap-2 sm:flex-row"
                onSubmit={(event) => {
                    event.preventDefault();
                    form.patch(depotSettings.url(), {
                        preserveScroll: true,
                        onSuccess: showFlash,
                        onError: showErrors,
                    });
                }}
            >
                <Input
                    value={form.data.index_url}
                    onChange={(event) =>
                        form.setData('index_url', event.target.value)
                    }
                    placeholder={source.default_index_url}
                    aria-label="Index URL"
                    className="font-mono text-xs"
                />
                <Button
                    type="submit"
                    variant="outline"
                    disabled={form.processing || !form.isDirty}
                >
                    {form.processing && <Spinner />}
                    Save URL
                </Button>
            </form>
            <p className="mt-1.5 text-[11px] text-muted-foreground">
                Leave empty to use the official depot. Must be https://.
            </p>
        </RecordSection>
    );
}

function UpdatesTab({
    source,
    items,
    busyKey,
    onUpdate,
}: {
    source: DepotSource;
    items: DepotItem[];
    busyKey: string | null;
    onUpdate: (item: DepotItem) => void;
}) {
    const [updatingAll, setUpdatingAll] = useState(false);
    const outdated = items.filter((item) => item.update_available);
    const installed = items.filter((item) => item.installed);

    return (
        <div className="grid gap-4 lg:grid-cols-3">
            <div className="space-y-4 lg:col-span-2">
                <RecordSection
                    title={`Available updates (${outdated.length})`}
                    description="Updating replaces the startup command, images, configuration, install script and variable definitions. The name, cargo bay and privileged setting stay, and servers keep their variable values."
                    actions={
                        outdated.length > 1 ? (
                            <Button
                                size="sm"
                                disabled={updatingAll}
                                onClick={() => {
                                    setUpdatingAll(true);
                                    router.post(
                                        depotUpdateAll.url(),
                                        {},
                                        {
                                            preserveScroll: true,
                                            onSuccess: showFlash,
                                            onError: showErrors,
                                            onFinish: () =>
                                                setUpdatingAll(false),
                                        },
                                    );
                                }}
                            >
                                {updatingAll && <Spinner />}
                                Update all
                            </Button>
                        ) : null
                    }
                >
                    {outdated.length === 0 ? (
                        <p className="text-sm text-muted-foreground">
                            {installed.length === 0
                                ? 'No cargo from the depot is installed yet.'
                                : installed.length === 1
                                  ? 'The installed depot cargo is up to date.'
                                  : `All ${installed.length} depot cargo are up to date.`}
                        </p>
                    ) : (
                        <div className="divide-y divide-border/60">
                            {outdated.map((item) => (
                                <div
                                    key={item.key}
                                    className="flex flex-col gap-3 py-4 first:pt-0 last:pb-0 sm:flex-row sm:items-start"
                                >
                                    <div className="min-w-0 flex-1">
                                        <div className="flex flex-wrap items-center gap-2">
                                            {item.installed ? (
                                                <Link
                                                    href={showCargo.url(
                                                        item.installed.id,
                                                    )}
                                                    className="text-sm font-medium text-foreground hover:underline"
                                                >
                                                    {item.installed.name}
                                                </Link>
                                            ) : null}
                                            <span className="inline-flex items-center gap-1 text-xs text-muted-foreground">
                                                <VersionBadge
                                                    version={
                                                        item.installed
                                                            ?.version ?? 1
                                                    }
                                                />
                                                <ArrowRight className="h-3 w-3" />
                                                <VersionBadge
                                                    version={item.version}
                                                />
                                            </span>
                                        </div>
                                        <div className="mt-3">
                                            <Changelog
                                                entries={item.pending_changes}
                                            />
                                        </div>
                                    </div>
                                    <Button
                                        size="sm"
                                        variant="outline"
                                        disabled={
                                            busyKey === item.key || updatingAll
                                        }
                                        onClick={() => onUpdate(item)}
                                    >
                                        {busyKey === item.key ? (
                                            <Spinner />
                                        ) : (
                                            <RefreshCw className="h-3.5 w-3.5" />
                                        )}
                                        Update
                                    </Button>
                                </div>
                            ))}
                        </div>
                    )}
                </RecordSection>
            </div>
            <SourceSection source={source} />
        </div>
    );
}

function ImagesTab({
    source,
    images,
}: {
    source: DepotSource;
    images: DepotImage[];
}) {
    const [scope, setScope] = useState('used');
    const [search, setSearch] = useState('');
    const [open, setOpen] = useState<string | null>(null);

    const filtered = useMemo(() => {
        const term = search.trim().toLowerCase();
        return images.filter(
            (image) =>
                (scope === 'all' || image.used_by.length > 0) &&
                (term === '' || image.image.toLowerCase().includes(term)),
        );
    }, [images, scope, search]);

    return (
        <div className="space-y-4">
            <p className="rounded-lg border border-border/70 bg-muted/30 px-3 py-2 text-xs text-muted-foreground">
                The depot rebuilds its images on the latest base image and
                security updates. Servers pull their image every time they
                start, so restarting a server picks up the newest build.
            </p>
            <div className="flex flex-col gap-4 sm:flex-row sm:items-center sm:justify-between">
                <SlidingTabs
                    tabs={[
                        { id: 'used', label: 'Used by depot cargo' },
                        { id: 'all', label: `All images (${images.length})` },
                    ]}
                    active={scope}
                    onChange={setScope}
                />
                <Input
                    value={search}
                    onChange={(event) => setSearch(event.target.value)}
                    placeholder="Search images…"
                    className="sm:max-w-xs"
                />
            </div>
            <div className="overflow-hidden rounded-xl border border-border/70">
                <table className="w-full text-sm">
                    <thead className="bg-muted/40">
                        <tr className="text-left text-xs text-muted-foreground">
                            <th className="w-8 py-2.5 pl-3" />
                            <th className="py-2.5 font-medium">Image</th>
                            <th className="hidden py-2.5 font-medium md:table-cell">
                                Used by
                            </th>
                            <th className="py-2.5 font-medium">Latest build</th>
                            <th className="py-2.5 pr-4 text-right font-medium">
                                Builds
                            </th>
                        </tr>
                    </thead>
                    <tbody className="divide-y divide-border/60">
                        {filtered.map((image) => {
                            const latest = image.builds[0];
                            const expanded = open === image.id;
                            return (
                                <Fragment key={image.id}>
                                    <tr
                                        className="cursor-pointer hover:bg-muted/30"
                                        onClick={() =>
                                            setOpen(expanded ? null : image.id)
                                        }
                                    >
                                        <td className="py-2.5 pl-3 text-muted-foreground">
                                            {expanded ? (
                                                <ChevronDown className="h-3.5 w-3.5" />
                                            ) : (
                                                <ChevronRight className="h-3.5 w-3.5" />
                                            )}
                                        </td>
                                        <td className="py-2.5">
                                            <code className="font-mono text-xs text-foreground">
                                                {image.image}
                                            </code>
                                        </td>
                                        <td className="hidden max-w-64 truncate py-2.5 pr-6 text-xs text-muted-foreground md:table-cell">
                                            {image.used_by.length > 0
                                                ? image.used_by
                                                      .map(
                                                          (entry) => entry.name,
                                                      )
                                                      .join(', ')
                                                : '—'}
                                        </td>
                                        <td className="py-2.5 text-xs text-muted-foreground">
                                            {latest
                                                ? formatRelativeTime(
                                                      latest.built_at,
                                                  )
                                                : '—'}
                                        </td>
                                        <td className="py-2.5 pr-4 text-right text-xs text-muted-foreground">
                                            {image.builds.length}
                                        </td>
                                    </tr>
                                    {expanded ? (
                                        <tr className="bg-muted/20">
                                            <td />
                                            <td
                                                colSpan={4}
                                                className="py-3 pr-4"
                                            >
                                                <p className="mb-2 text-xs text-muted-foreground">
                                                    {image.platforms.join(', ')}
                                                </p>
                                                {image.builds.length === 0 ? (
                                                    <p className="text-xs text-muted-foreground">
                                                        {source.kind ===
                                                        'built-in'
                                                            ? 'No build history yet. Check for updates to fetch it from the depot.'
                                                            : 'The depot has not published a build of this image yet.'}
                                                    </p>
                                                ) : (
                                                    <ol className="space-y-3">
                                                        {image.builds.map(
                                                            (build) => (
                                                                <li
                                                                    key={
                                                                        build.digest
                                                                    }
                                                                >
                                                                    <div className="flex flex-wrap items-center gap-x-3 gap-y-1 text-xs text-muted-foreground">
                                                                        <span className="font-medium text-foreground">
                                                                            {formatDate(
                                                                                build.built_at,
                                                                                true,
                                                                            )}
                                                                        </span>
                                                                        <code className="font-mono">
                                                                            {
                                                                                build.tag
                                                                            }
                                                                        </code>
                                                                        <code
                                                                            className="font-mono"
                                                                            title={
                                                                                build.digest
                                                                            }
                                                                        >
                                                                            {shortDigest(
                                                                                build.digest,
                                                                            )}
                                                                        </code>
                                                                        <a
                                                                            href={commitUrl(
                                                                                source,
                                                                                build.commit,
                                                                            )}
                                                                            target="_blank"
                                                                            rel="noopener noreferrer"
                                                                            className="font-mono hover:text-foreground hover:underline"
                                                                            onClick={(
                                                                                event,
                                                                            ) =>
                                                                                event.stopPropagation()
                                                                            }
                                                                        >
                                                                            {build.commit.slice(
                                                                                0,
                                                                                7,
                                                                            )}
                                                                        </a>
                                                                    </div>
                                                                    <ul className="mt-1 list-disc pl-5 text-xs text-foreground">
                                                                        {build.changes.map(
                                                                            (
                                                                                change,
                                                                            ) => (
                                                                                <li
                                                                                    key={
                                                                                        change
                                                                                    }
                                                                                >
                                                                                    {
                                                                                        change
                                                                                    }
                                                                                </li>
                                                                            ),
                                                                        )}
                                                                    </ul>
                                                                </li>
                                                            ),
                                                        )}
                                                    </ol>
                                                )}
                                            </td>
                                        </tr>
                                    ) : null}
                                </Fragment>
                            );
                        })}
                    </tbody>
                </table>
                {filtered.length === 0 ? (
                    <p className="px-4 py-8 text-center text-xs text-muted-foreground">
                        No images match your filters.
                    </p>
                ) : null}
            </div>
        </div>
    );
}

function HistoryTab({ history }: { history: HistoryEntry[] }) {
    if (history.length === 0) {
        return (
            <RecordSection title="History">
                <p className="text-sm text-muted-foreground">
                    Cargo installed or updated from the depot shows up here.
                </p>
            </RecordSection>
        );
    }

    return (
        <RecordSection
            title="History"
            description="Every install and update from the depot, newest first."
        >
            <ol className="divide-y divide-border/60">
                {history.map((entry) => (
                    <li
                        key={entry.id}
                        className="flex flex-col gap-2 py-3 first:pt-0 last:pb-0 sm:flex-row"
                    >
                        <div className="w-40 shrink-0 text-xs text-muted-foreground">
                            <p title={formatDate(entry.created_at, true)}>
                                {formatRelativeTime(entry.created_at)}
                            </p>
                            <p>{entry.user ? entry.user.name : 'System'}</p>
                        </div>
                        <div className="min-w-0 flex-1">
                            <p className="text-sm text-foreground">
                                {entry.action === 'installed'
                                    ? 'Installed '
                                    : 'Updated '}
                                {entry.cargo_id ? (
                                    <Link
                                        href={showCargo.url(entry.cargo_id)}
                                        className="font-medium hover:underline"
                                    >
                                        {entry.cargo_name}
                                    </Link>
                                ) : (
                                    <span className="font-medium">
                                        {entry.cargo_name}
                                    </span>
                                )}{' '}
                                <span className="inline-flex items-center gap-1 align-middle">
                                    {entry.from_version ? (
                                        <>
                                            <VersionBadge
                                                version={entry.from_version}
                                            />
                                            <ArrowRight className="h-3 w-3 text-muted-foreground" />
                                        </>
                                    ) : null}
                                    <VersionBadge version={entry.to_version} />
                                </span>
                            </p>
                            {entry.action === 'updated' &&
                            entry.changes.length > 0 ? (
                                <ul className="mt-1 list-disc pl-5 text-xs text-muted-foreground">
                                    {entry.changes.flatMap((release) =>
                                        release.changes.map((change) => (
                                            <li
                                                key={`${release.version}-${change}`}
                                            >
                                                {change}
                                            </li>
                                        )),
                                    )}
                                </ul>
                            ) : null}
                        </div>
                    </li>
                ))}
            </ol>
        </RecordSection>
    );
}

export default function Depot({
    source,
    categories,
    items,
    images,
    history,
    tab,
}: Props) {
    const [busyKey, setBusyKey] = useState<string | null>(null);
    const [checking, setChecking] = useState(false);
    const [removeTarget, setRemoveTarget] = useState<DepotItem | null>(null);
    const [changelogFor, setChangelogFor] = useState<DepotItem | null>(null);

    const updates = items.filter((item) => item.update_available).length;
    const installed = items.filter((item) => item.installed).length;

    const tabs = [
        { id: 'catalog', label: 'Catalog' },
        {
            id: 'updates',
            label: updates > 0 ? `Updates (${updates})` : 'Updates',
        },
        { id: 'images', label: 'Images' },
        { id: 'history', label: 'History' },
    ];

    const install = (item: DepotItem) => {
        setBusyKey(item.key);
        router.post(
            depotInstall.url(item.key),
            {},
            {
                preserveScroll: true,
                preserveState: true,
                onSuccess: showFlash,
                onError: showErrors,
                onFinish: () => setBusyKey(null),
            },
        );
    };

    const update = (item: DepotItem) => {
        if (!item.installed) {
            return;
        }
        setBusyKey(item.key);
        router.post(
            depotUpdate.url(item.installed.id),
            {},
            {
                preserveScroll: true,
                preserveState: true,
                onSuccess: showFlash,
                onError: showErrors,
                onFinish: () => setBusyKey(null),
            },
        );
    };

    const remove = (item: DepotItem) => {
        setBusyKey(item.key);
        router.delete(depotDestroy.url(item.key), {
            preserveScroll: true,
            preserveState: true,
            onSuccess: showFlash,
            onError: showErrors,
            onFinish: () => {
                setBusyKey(null);
                setRemoveTarget(null);
            },
        });
    };

    return (
        <RecordPage
            title="Depot"
            subtitle={`Ready-made cargo and the images it runs on. ${items.length} entries · ${installed} installed.`}
            back={{ href: adminCargo.url(), label: 'Cargo' }}
            breadcrumbs={[
                { title: 'Admin', href: '/admin' },
                { title: 'Depot', href: depotIndex.url() },
            ]}
            leading={
                <div className="flex size-12 shrink-0 items-center justify-center rounded-lg bg-muted">
                    <Package className="size-6 text-muted-foreground" />
                </div>
            }
            badges={
                <>
                    <span className="rounded-full bg-muted px-2 py-0.5 text-xs font-medium text-muted-foreground">
                        {source.kind === 'fetched' && source.generated_at
                            ? `Index from ${formatDate(source.generated_at)}`
                            : 'Built-in catalog'}
                    </span>
                    {updates > 0 ? (
                        <span className="rounded-full bg-amber-500/10 px-2 py-0.5 text-xs font-medium text-amber-600 dark:text-amber-400">
                            {updates} update{updates === 1 ? '' : 's'} available
                        </span>
                    ) : null}
                </>
            }
            actions={
                <>
                    <a
                        href={source.source_url}
                        target="_blank"
                        rel="noopener noreferrer"
                        className={buttonVariants({
                            variant: 'outline',
                            size: 'sm',
                        })}
                    >
                        <ExternalLink className="h-3.5 w-3.5" />
                        Source
                    </a>
                    <Button
                        size="sm"
                        disabled={checking}
                        onClick={() => {
                            setChecking(true);
                            router.post(
                                depotRefresh.url(),
                                {},
                                {
                                    preserveScroll: true,
                                    preserveState: true,
                                    onSuccess: showFlash,
                                    onError: showErrors,
                                    onFinish: () => setChecking(false),
                                },
                            );
                        }}
                    >
                        {checking ? (
                            <Spinner />
                        ) : (
                            <RefreshCw className="h-3.5 w-3.5" />
                        )}
                        Check for updates
                    </Button>
                </>
            }
            tabs={tabs}
            tab={tab}
            overlays={
                <>
                    <ConfirmDeleteDialog
                        open={removeTarget !== null}
                        onOpenChange={(value) => {
                            if (!value) {
                                setRemoveTarget(null);
                            }
                        }}
                        title={`Remove ${removeTarget?.name ?? 'cargo'}?`}
                        description="The cargo is deleted. It can only be removed while no servers use it."
                        loading={busyKey === removeTarget?.key}
                        onConfirm={() => {
                            if (removeTarget) {
                                remove(removeTarget);
                            }
                        }}
                    />
                    <Dialog
                        open={changelogFor !== null}
                        onOpenChange={(value) => {
                            if (!value) {
                                setChangelogFor(null);
                            }
                        }}
                    >
                        <DialogContent className="max-h-[80vh] overflow-y-auto">
                            <DialogTitle>{changelogFor?.name}</DialogTitle>
                            <DialogDescription>
                                Changelog · latest is v{changelogFor?.version}
                                {changelogFor?.installed
                                    ? `, installed is v${changelogFor.installed.version}`
                                    : ''}
                            </DialogDescription>
                            {changelogFor ? (
                                <Changelog entries={changelogFor.changelog} />
                            ) : null}
                        </DialogContent>
                    </Dialog>
                </>
            }
        >
            {(active) => (
                <>
                    {active === 'catalog' && (
                        <CatalogTab
                            categories={categories}
                            items={items}
                            busyKey={busyKey}
                            onInstall={install}
                            onRemove={setRemoveTarget}
                            onUpdate={update}
                            onChangelog={setChangelogFor}
                        />
                    )}
                    {active === 'updates' && (
                        <UpdatesTab
                            source={source}
                            items={items}
                            busyKey={busyKey}
                            onUpdate={update}
                        />
                    )}
                    {active === 'images' && (
                        <ImagesTab source={source} images={images} />
                    )}
                    {active === 'history' && <HistoryTab history={history} />}
                </>
            )}
        </RecordPage>
    );
}
