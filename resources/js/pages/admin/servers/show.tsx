import { Link, router, useForm } from '@inertiajs/react';
import { Download, PauseCircle, RotateCcw } from 'lucide-react';
import { useState } from 'react';
import { ConfirmDeleteDialog } from '@/components/admin/data-table';
import {
    ActionRow,
    DetailList,
    RecordPage,
    RecordSection,
} from '@/components/admin/record-page';
import {
    AllocationsTab,
    formatCpuLimit,
    formatLimit,
    hasFailureWarning,
    ServerFormFields,
    StartupTab,
    statusLabel,
    TransferTab,
} from '@/components/admin/server-parts';
import type {
    AdminServer,
    AllocationOption,
    CargoOption,
    NodeOption,
    ServerFormData,
    UserOption,
} from '@/components/admin/server-parts';
import { Button, buttonVariants } from '@/components/ui/button';
import { SearchableSelect } from '@/components/ui/searchable-select';
import { toast } from '@/components/ui/sonner';
import { Spinner } from '@/components/ui/spinner';
import { useFlashWarning } from '@/hooks/use-flash-warning';
import { formatDate, formatRelativeTime } from '@/lib/format';
import { formatServerAddress } from '@/lib/server-runtime';
import { cn } from '@/lib/utils';
import {
    destroy,
    index as adminServers,
    installLog,
    reinstall,
    show,
    suspend,
    unsuspend,
    update,
} from '@/routes/admin/servers';
import {
    destroy as detachMount,
    store as attachMount,
} from '@/routes/admin/servers/mounts';
import { index as adminMounts } from '@/routes/admin/mounts';

type ServerEvent = {
    id: number;
    kind: string;
    message: string | null;
    user: { id: number; name: string } | null;
    created_at: string | null;
};

type Props = {
    server: AdminServer;
    history: ServerEvent[];
    installing_since: string | null;
    users: UserOption[];
    nodes: NodeOption[];
    allocations: AllocationOption[];
    cargo: CargoOption[];
    mounts: ServerMount[];
    tab: string;
};

type ServerMount = {
    id: number;
    name: string;
    description: string | null;
    source: string;
    target: string;
    read_only: boolean;
    attached: boolean;
};

const TABS = [
    { id: 'overview', label: 'Overview' },
    { id: 'settings', label: 'Settings' },
    { id: 'allocations', label: 'Allocations' },
    { id: 'startup', label: 'Startup' },
    { id: 'mounts', label: 'Mounts' },
    { id: 'history', label: 'History' },
    { id: 'transfer', label: 'Transfer' },
    { id: 'danger', label: 'Danger' },
];

type Confirming = 'reinstall' | 'rerun-installer' | 'suspend' | 'delete' | null;

function showErrors(errors: Record<string, string>) {
    Object.values(errors).forEach((message) => toast.error(message));
}

function StatusPill({ server }: { server: AdminServer }) {
    if (server.suspended_at) {
        return (
            <span className="inline-flex items-center gap-1 rounded-full bg-destructive/10 px-2 py-0.5 text-xs font-medium text-destructive">
                <PauseCircle className="size-3" />
                Suspended
            </span>
        );
    }

    return (
        <span
            className={cn(
                'rounded-full px-2 py-0.5 text-xs font-medium',
                server.status === 'running'
                    ? 'bg-emerald-500/10 text-emerald-700 dark:text-emerald-400'
                    : server.status === 'install_failed'
                      ? 'bg-destructive/10 text-destructive'
                      : 'bg-muted text-muted-foreground',
            )}
        >
            {statusLabel(server.status)}
        </span>
    );
}

function MountsTab({
    server,
    mounts,
}: {
    server: AdminServer;
    mounts: ServerMount[];
}) {
    const [adding, setAdding] = useState('');
    const attached = mounts.filter((mount) => mount.attached);
    const available = mounts.filter((mount) => !mount.attached);

    return (
        <div className="max-w-3xl space-y-4">
            <RecordSection
                title="Attach a mount"
                description="The server sees the mount from its next start."
            >
                {mounts.length === 0 ? (
                    <p className="text-sm text-muted-foreground">
                        There are no mounts yet.{' '}
                        <Link
                            href={adminMounts.url()}
                            className="font-medium text-foreground hover:underline"
                        >
                            Create one
                        </Link>{' '}
                        first.
                    </p>
                ) : (
                    <div className="flex gap-2">
                        <SearchableSelect
                            className="flex-1"
                            options={available.map((mount) => ({
                                value: String(mount.id),
                                label: mount.name,
                                description: `${mount.source} → ${mount.target}`,
                            }))}
                            value={adding}
                            onValueChange={setAdding}
                            placeholder="Choose a mount"
                            searchPlaceholder="Search mounts"
                            emptyMessage="Every mount is already attached."
                            disabled={available.length === 0}
                        />
                        <Button
                            disabled={!adding}
                            onClick={() =>
                                router.post(
                                    attachMount.url(server.id),
                                    { mount_id: Number(adding) },
                                    {
                                        preserveScroll: true,
                                        onSuccess: () => setAdding(''),
                                        onError: showErrors,
                                    },
                                )
                            }
                        >
                            Attach
                        </Button>
                    </div>
                )}
            </RecordSection>

            <RecordSection title={`Attached (${attached.length})`}>
                {attached.length === 0 ? (
                    <p className="text-sm text-muted-foreground">
                        No mounts are attached to this server.
                    </p>
                ) : (
                    <table className="w-full text-sm">
                        <thead>
                            <tr className="text-left text-xs text-muted-foreground">
                                <th className="pb-2 font-medium">Mount</th>
                                <th className="pb-2 font-medium">Paths</th>
                                <th className="pb-2 font-medium">Access</th>
                                <th className="pb-2" />
                            </tr>
                        </thead>
                        <tbody className="divide-y divide-border/60">
                            {attached.map((mount) => (
                                <tr key={mount.id}>
                                    <td className="py-2.5 font-medium text-foreground">
                                        {mount.name}
                                    </td>
                                    <td className="py-2.5 font-mono text-xs text-muted-foreground">
                                        {mount.source} → {mount.target}
                                    </td>
                                    <td className="py-2.5 text-xs text-muted-foreground">
                                        {mount.read_only
                                            ? 'Read only'
                                            : 'Read & write'}
                                    </td>
                                    <td className="py-2.5 text-right">
                                        <Button
                                            variant="ghost"
                                            size="sm"
                                            onClick={() =>
                                                router.delete(
                                                    detachMount.url({
                                                        server: server.id,
                                                        mount: mount.id,
                                                    }),
                                                    {
                                                        preserveScroll: true,
                                                        onError: showErrors,
                                                    },
                                                )
                                            }
                                        >
                                            Detach
                                        </Button>
                                    </td>
                                </tr>
                            ))}
                        </tbody>
                    </table>
                )}
            </RecordSection>
        </div>
    );
}

/** How long an install may run before the page suggests it is stuck: skyportd's default limit. */
const STUCK_INSTALL_MS = 2 * 60 * 60 * 1000;

const EVENT_LABELS: Record<string, string> = {
    created: 'Server created',
    install_started: 'Install started',
    installed: 'Install finished',
    install_failed: 'Install failed',
    error: 'Error reported',
    reinstall_requested: 'Reinstall requested',
    suspended: 'Suspended',
    unsuspended: 'Unsuspended',
};

function eventTone(kind: string): string {
    switch (kind) {
        case 'install_failed':
        case 'error':
            return 'bg-destructive';
        case 'installed':
            return 'bg-emerald-500';
        case 'suspended':
            return 'bg-amber-500';
        default:
            return 'bg-muted-foreground/50';
    }
}

function HistoryTab({ history }: { history: ServerEvent[] }) {
    if (history.length === 0) {
        return (
            <RecordSection title="History">
                <p className="text-sm text-muted-foreground">
                    Nothing has happened to this server yet.
                </p>
            </RecordSection>
        );
    }

    return (
        <RecordSection
            title="History"
            description="Installs, failures and admin actions, newest first. skyportd reports install results and crashes as they happen."
        >
            <ol className="relative space-y-0">
                {history.map((event, index) => (
                    <li key={event.id} className="relative flex gap-3 pb-5">
                        {index < history.length - 1 && (
                            <span
                                aria-hidden="true"
                                className="absolute top-4 bottom-0 left-[4.5px] w-px bg-border"
                            />
                        )}
                        <span
                            className={cn(
                                'relative mt-1.5 size-2.5 shrink-0 rounded-full ring-4 ring-background',
                                eventTone(event.kind),
                            )}
                        />
                        <div className="min-w-0 flex-1">
                            <div className="flex flex-wrap items-baseline justify-between gap-x-4 gap-y-0.5">
                                <p className="text-sm font-medium text-foreground">
                                    {EVENT_LABELS[event.kind] ?? event.kind}
                                </p>
                                {event.created_at && (
                                    <time
                                        className="text-xs text-muted-foreground"
                                        dateTime={event.created_at}
                                        title={formatDate(
                                            event.created_at,
                                            true,
                                        )}
                                    >
                                        {formatRelativeTime(event.created_at)}
                                    </time>
                                )}
                            </div>
                            <p className="text-xs text-muted-foreground">
                                {event.user
                                    ? `By ${event.user.name}`
                                    : 'Reported by skyportd'}
                            </p>
                            {event.message && (
                                <p
                                    className={cn(
                                        'mt-1.5 text-xs',
                                        event.kind === 'install_failed' ||
                                            event.kind === 'error'
                                            ? 'rounded-md bg-muted/60 px-2.5 py-1.5 font-mono text-foreground'
                                            : 'text-muted-foreground',
                                    )}
                                >
                                    {event.message}
                                </p>
                            )}
                        </div>
                    </li>
                ))}
            </ol>
        </RecordSection>
    );
}

export default function ShowServer({
    server,
    history,
    installing_since,
    users,
    nodes,
    allocations,
    cargo,
    mounts,
    tab,
}: Props) {
    useFlashWarning();
    const [confirming, setConfirming] = useState<Confirming>(null);
    const [working, setWorking] = useState(false);
    const isSuspended = Boolean(server.suspended_at);

    const form = useForm<ServerFormData>({
        name: server.name,
        user_id: server.user.id,
        node_id: server.node.id,
        cargo_id: server.cargo.id,
        allocation_id: server.allocation?.id ?? '',
        memory_mib: server.memory_mib,
        cpu_limit: server.cpu_limit,
        cpu_pinning: server.cpu_pinning ?? '',
        io_weight: server.io_weight,
        disk_mib: server.disk_mib,
        backup_limit: server.backup_limit,
        allocation_limit: server.allocation_limit ?? '',
        database_limit: server.database_limit,
        skip_install_script: server.skip_install_script ?? false,
    });

    const act = (
        method: 'post' | 'delete',
        url: string,
        success?: string,
        data?: Record<string, boolean | string | number>,
    ) => {
        setWorking(true);
        router.visit(url, {
            method,
            data,
            preserveScroll: true,
            onSuccess: (page) => {
                setConfirming(null);
                if (success && !hasFailureWarning(page.props)) {
                    toast.success(success);
                }
            },
            onError: showErrors,
            onFinish: () => setWorking(false),
        });
    };

    const save = (event: React.FormEvent) => {
        event.preventDefault();
        form.patch(update.url(server.id), {
            preserveScroll: true,
            onSuccess: (page) => {
                if (!hasFailureWarning(page.props)) {
                    toast.success('Server updated');
                }
            },
            onError: showErrors,
        });
    };

    const extraAllocations = Math.max(
        0,
        server.allocations.length - (server.allocation ? 1 : 0),
    );

    return (
        <RecordPage
            title={server.name}
            subtitle={
                <>
                    {server.cargo.name} on{' '}
                    <Link
                        href={`/admin/nodes/${server.node.id}`}
                        className="hover:text-foreground"
                    >
                        {server.node.name}
                    </Link>{' '}
                    · owned by{' '}
                    <Link
                        href={`/admin/users/${server.user.id}`}
                        className="hover:text-foreground"
                    >
                        {server.user.name}
                    </Link>
                </>
            }
            back={{ href: adminServers.url(), label: 'Servers' }}
            breadcrumbs={[
                { title: 'Admin', href: '/admin' },
                { title: 'Servers', href: adminServers.url() },
                { title: server.name, href: show.url(server.id) },
            ]}
            badges={<StatusPill server={server} />}
            actions={
                <Link
                    href={`/server/${server.id}/console`}
                    className={buttonVariants({
                        size: 'sm',
                        variant: 'outline',
                    })}
                >
                    Open console
                </Link>
            }
            tabs={TABS}
            tab={tab}
            overlays={
                <>
                    <ConfirmDeleteDialog
                        open={confirming === 'rerun-installer'}
                        onOpenChange={(open) => !open && setConfirming(null)}
                        title={`Re-run installer for ${server.name}?`}
                        description="This stops the server, keeps its existing files, and runs the cargo installer again (useful for re-downloading the server jar). The server starts once the installer succeeds."
                        confirmLabel="Re-run installer"
                        loading={working}
                        onConfirm={() =>
                            act(
                                'post',
                                reinstall.url(server.id),
                                `${server.name} installer re-run requested`,
                                { keep_files: true },
                            )
                        }
                    />
                    <ConfirmDeleteDialog
                        open={confirming === 'reinstall'}
                        onOpenChange={(open) => !open && setConfirming(null)}
                        title={`Reinstall ${server.name}?`}
                        description="This deletes the server's files and runs the cargo installer again. The server starts once the reinstall succeeds."
                        confirmLabel="Reinstall"
                        loading={working}
                        onConfirm={() =>
                            act(
                                'post',
                                reinstall.url(server.id),
                                `${server.name} reinstall requested`,
                            )
                        }
                    />
                    <ConfirmDeleteDialog
                        open={confirming === 'suspend'}
                        onOpenChange={(open) => !open && setConfirming(null)}
                        title={`${isSuspended ? 'Unsuspend' : 'Suspend'} ${server.name}?`}
                        description={
                            isSuspended
                                ? 'The owner and subusers get their access back. The server stays stopped until someone starts it.'
                                : 'The server is stopped, and its owner and subusers lose access (panel, API, SFTP and console) until it is unsuspended.'
                        }
                        confirmLabel={isSuspended ? 'Unsuspend' : 'Suspend'}
                        loading={working}
                        onConfirm={() =>
                            act(
                                'post',
                                (isSuspended ? unsuspend : suspend).url(
                                    server.id,
                                ),
                            )
                        }
                    />
                    <ConfirmDeleteDialog
                        open={confirming === 'delete'}
                        onOpenChange={(open) => !open && setConfirming(null)}
                        title={`Delete ${server.name}?`}
                        description="This can't be undone. The server, its files on the node and its databases are removed. If skyportd can't be reached, the server is removed from the panel anyway."
                        loading={working}
                        onConfirm={() => act('delete', destroy.url(server.id))}
                    />
                </>
            }
        >
            {(active) => (
                <>
                    {active === 'overview' && (
                        <div className="space-y-4">
                            {installing_since &&
                                Date.now() -
                                    new Date(installing_since).getTime() >
                                    STUCK_INSTALL_MS && (
                                    <div className="flex flex-wrap items-start justify-between gap-4 rounded-lg border border-amber-500/30 bg-amber-500/5 p-4">
                                        <div>
                                            <p className="text-sm font-semibold text-amber-700 dark:text-amber-400">
                                                This install may be stuck
                                            </p>
                                            <p className="mt-1 max-w-xl text-sm text-muted-foreground">
                                                It started{' '}
                                                {formatRelativeTime(
                                                    installing_since,
                                                )}
                                                . skyportd stops installs after
                                                2 hours by default and reports
                                                the failure; if nothing arrives,
                                                the node may be offline. Check
                                                the install log, or reinstall.
                                            </p>
                                        </div>
                                        <div className="flex gap-2">
                                            <a
                                                href={installLog.url(server.id)}
                                                className={buttonVariants({
                                                    size: 'table',
                                                    variant: 'outline',
                                                })}
                                            >
                                                <Download className="h-3.5 w-3.5" />
                                                Install log
                                            </a>
                                            <Button
                                                size="table"
                                                variant="outline"
                                                onClick={() =>
                                                    setConfirming('reinstall')
                                                }
                                            >
                                                <RotateCcw className="h-3.5 w-3.5" />
                                                Reinstall
                                            </Button>
                                        </div>
                                    </div>
                                )}
                            {server.status === 'install_failed' && (
                                <div className="rounded-lg border border-destructive/30 bg-destructive/5 p-4">
                                    <div className="flex flex-wrap items-start justify-between gap-4">
                                        <div>
                                            <p className="text-sm font-semibold text-destructive">
                                                The install failed
                                            </p>
                                            <p className="mt-1 text-sm text-muted-foreground">
                                                Download the install log, then
                                                reinstall to rebuild the server
                                                from scratch.
                                            </p>
                                        </div>
                                        <div className="flex gap-2">
                                            <a
                                                href={installLog.url(server.id)}
                                                className={buttonVariants({
                                                    size: 'table',
                                                    variant: 'outline',
                                                })}
                                            >
                                                <Download className="h-3.5 w-3.5" />
                                                Install log
                                            </a>
                                            <Button
                                                size="table"
                                                variant="destructive"
                                                onClick={() =>
                                                    setConfirming('reinstall')
                                                }
                                            >
                                                <RotateCcw className="h-3.5 w-3.5" />
                                                Reinstall
                                            </Button>
                                        </div>
                                    </div>
                                    {server.last_error && (
                                        <p className="mt-3 rounded-md bg-background/80 px-3 py-2 font-mono text-xs text-foreground">
                                            {server.last_error}
                                        </p>
                                    )}
                                </div>
                            )}
                            <div className="grid gap-4 lg:grid-cols-3">
                                <RecordSection
                                    title="Details"
                                    className="lg:col-span-2"
                                >
                                    <DetailList
                                        items={[
                                            {
                                                label: 'Server ID',
                                                value: `#${server.id}`,
                                            },
                                            {
                                                label: 'Owner',
                                                value: `${server.user.name} · ${server.user.email}`,
                                            },
                                            {
                                                label: 'Node',
                                                value: server.node.name,
                                            },
                                            {
                                                label: 'Cargo',
                                                value: server.cargo.name,
                                            },
                                            {
                                                label: 'Address',
                                                value: formatServerAddress(
                                                    server.allocation,
                                                ),
                                            },
                                            {
                                                label: 'Docker image',
                                                value:
                                                    server.docker_image_override ||
                                                    server.docker_image ||
                                                    'Cargo default',
                                            },
                                            {
                                                label: 'Created',
                                                value: formatDate(
                                                    server.created_at,
                                                    true,
                                                ),
                                            },
                                            {
                                                label: 'Last updated',
                                                value: formatRelativeTime(
                                                    server.updated_at,
                                                ),
                                            },
                                        ]}
                                    />
                                </RecordSection>
                                <RecordSection title="Limits">
                                    <DetailList
                                        items={[
                                            {
                                                label: 'Memory',
                                                value: formatLimit(
                                                    server.memory_mib,
                                                    'MiB',
                                                ),
                                            },
                                            {
                                                label: 'CPU',
                                                value: formatCpuLimit(
                                                    server.cpu_limit,
                                                ),
                                            },
                                            {
                                                label: 'Disk',
                                                value: formatLimit(
                                                    server.disk_mib,
                                                    'MiB',
                                                ),
                                            },
                                            {
                                                label: 'Databases',
                                                value:
                                                    server.database_limit <= 0
                                                        ? 'Disabled'
                                                        : `${server.databases_count ?? 0} / ${server.database_limit}`,
                                            },
                                            {
                                                label: 'Backups',
                                                value: String(
                                                    server.backup_limit,
                                                ),
                                            },
                                            {
                                                label: 'Extra allocations',
                                                value: `${extraAllocations}${server.allocation_limit != null ? ` / ${server.allocation_limit}` : ''}`,
                                            },
                                        ]}
                                    />
                                </RecordSection>
                            </div>
                        </div>
                    )}

                    {active === 'settings' && (
                        <form onSubmit={save} className="max-w-3xl space-y-4">
                            <RecordSection
                                title="Server"
                                description="Ownership, primary allocation and resource limits. Resource changes apply at once if the server is offline, otherwise at its next restart. The node and cargo can't be changed yet."
                            >
                                <ServerFormFields
                                    data={form.data}
                                    setData={form.setData}
                                    errors={form.errors}
                                    users={users}
                                    nodes={nodes}
                                    allocations={allocations}
                                    cargo={cargo}
                                    lockPlacement
                                />
                            </RecordSection>
                            <div className="flex justify-end">
                                <Button
                                    type="submit"
                                    disabled={form.processing}
                                >
                                    {form.processing && <Spinner />}
                                    Save changes
                                </Button>
                            </div>
                        </form>
                    )}

                    {active === 'allocations' && (
                        <AllocationsTab
                            server={server}
                            allocations={allocations}
                        />
                    )}

                    {active === 'startup' && (
                        <StartupTab
                            server={server}
                            variables={
                                cargo.find(
                                    (item) => item.id === server.cargo.id,
                                )?.variables ?? []
                            }
                            onClose={() => {}}
                        />
                    )}

                    {active === 'mounts' && (
                        <MountsTab server={server} mounts={mounts} />
                    )}

                    {active === 'history' && <HistoryTab history={history} />}

                    {active === 'transfer' && (
                        <TransferTab
                            server={server}
                            nodes={nodes}
                            allocations={allocations}
                            onClose={() => {}}
                        />
                    )}

                    {active === 'danger' && (
                        <RecordSection title="Danger zone">
                            <div className="divide-y divide-border/60">
                                <ActionRow
                                    title={
                                        isSuspended ? 'Unsuspend' : 'Suspend'
                                    }
                                    description={
                                        isSuspended
                                            ? 'Give the owner and subusers their access back.'
                                            : 'Stop the server and lock its owner and subusers out until it is unsuspended.'
                                    }
                                >
                                    <Button
                                        size="sm"
                                        variant={
                                            isSuspended
                                                ? 'outline'
                                                : 'destructive'
                                        }
                                        onClick={() => setConfirming('suspend')}
                                    >
                                        {isSuspended ? 'Unsuspend' : 'Suspend'}
                                    </Button>
                                </ActionRow>
                                <ActionRow
                                    title="Re-run installer"
                                    description="Keep existing files and run the cargo installer again to re-download the server jar."
                                >
                                    <Button
                                        size="sm"
                                        variant="outline"
                                        onClick={() =>
                                            setConfirming('rerun-installer')
                                        }
                                    >
                                        Re-run installer
                                    </Button>
                                </ActionRow>
                                <ActionRow
                                    title="Reinstall"
                                    description="Delete the server's files and run the cargo installer again."
                                >
                                    <Button
                                        size="sm"
                                        variant="destructive"
                                        onClick={() =>
                                            setConfirming('reinstall')
                                        }
                                    >
                                        Reinstall
                                    </Button>
                                </ActionRow>
                                <ActionRow
                                    title="Delete server"
                                    description="Remove the server and its files. If skyportd is down, it's removed from the panel anyway."
                                >
                                    <Button
                                        size="sm"
                                        variant="destructive"
                                        onClick={() => setConfirming('delete')}
                                    >
                                        Delete
                                    </Button>
                                </ActionRow>
                            </div>
                        </RecordSection>
                    )}
                </>
            )}
        </RecordPage>
    );
}
