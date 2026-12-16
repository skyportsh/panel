import { Link, router, useForm } from '@inertiajs/react';
import { Construction } from 'lucide-react';
import { useEffect, useState } from 'react';
import {
    ConfigureTab,
    NodeAllocations,
    NodeConnectionIndicator,
    NodeFormFields,
    resolveNodePresence,
} from '@/components/admin/node-parts';
import type {
    AdminNode,
    LocationOption,
    NodeFormData,
} from '@/components/admin/node-parts';
import {
    ActionRow,
    DetailList,
    RecordPage,
    RecordSection,
} from '@/components/admin/record-page';
import { ConfirmDeleteDialog } from '@/components/admin/data-table';
import { CountryFlagIcon } from '@/components/country-flag';
import InputError from '@/components/input-error';
import { Button } from '@/components/ui/button';
import { Input } from '@/components/ui/input';
import { Label } from '@/components/ui/label';
import { toast } from '@/components/ui/sonner';
import { Spinner } from '@/components/ui/spinner';
import { Switch } from '@/components/ui/switch';
import { formatDate, formatRelativeTime } from '@/lib/format';
import { cn } from '@/lib/utils';
import {
    destroy,
    index as adminNodes,
    show,
    update,
} from '@/routes/admin/nodes';

type NodeServer = {
    id: number;
    name: string;
    status: string;
    memory_mib: number;
    disk_mib: number;
    cpu_limit: number;
    owner: { id: number; name: string; email: string };
};

type Usage = {
    memory_mib: number;
    memory_ceiling: number | null;
    disk_mib: number;
    disk_ceiling: number | null;
};

type Props = {
    node: AdminNode;
    servers: NodeServer[];
    usage: Usage;
    locations: LocationOption[];
    tab: string;
};

const TABS = [
    { id: 'overview', label: 'Overview' },
    { id: 'settings', label: 'Settings' },
    { id: 'allocations', label: 'Allocations' },
    { id: 'configuration', label: 'Configuration' },
    { id: 'servers', label: 'Servers' },
    { id: 'danger', label: 'Danger' },
];

type SettingsForm = NodeFormData & {
    description: string;
    memory_mib: number;
    memory_overallocate: number;
    disk_mib: number;
    disk_overallocate: number;
    maintenance_mode: boolean;
};

function mib(value: number): string {
    return value >= 1024
        ? `${(value / 1024).toLocaleString(undefined, { maximumFractionDigits: 1 })} GiB`
        : `${value} MiB`;
}

function UsageMeter({
    label,
    used,
    ceiling,
    limit,
}: {
    label: string;
    used: number;
    ceiling: number | null;
    limit: number;
}) {
    const percent = ceiling ? Math.min(100, (used / ceiling) * 100) : 0;

    return (
        <div className="space-y-2">
            <div className="flex items-baseline justify-between gap-2">
                <span className="text-sm text-muted-foreground">{label}</span>
                <span className="text-sm font-medium text-foreground">
                    {mib(used)}
                    <span className="text-muted-foreground">
                        {' '}
                        / {ceiling ? mib(ceiling) : 'unlimited'}
                    </span>
                </span>
            </div>
            <div className="h-1.5 overflow-hidden rounded-full bg-muted">
                <div
                    className={cn(
                        'h-full rounded-full transition-all',
                        percent >= 90
                            ? 'bg-destructive'
                            : percent >= 75
                              ? 'bg-amber-500'
                              : 'bg-emerald-500',
                    )}
                    style={{ width: ceiling ? `${percent}%` : '0%' }}
                />
            </div>
            {ceiling !== null && ceiling > limit && (
                <p className="text-xs text-muted-foreground">
                    {mib(limit)} plus overallocation
                </p>
            )}
        </div>
    );
}

function showErrors(errors: Record<string, string>) {
    Object.values(errors).forEach((message) => toast.error(message));
}

export default function ShowNode({
    node,
    servers,
    usage,
    locations,
    tab,
}: Props) {
    const [now, setNow] = useState(() => Date.now());
    const [confirmDelete, setConfirmDelete] = useState(false);
    const [deleting, setDeleting] = useState(false);
    const presence = resolveNodePresence(node);

    useEffect(() => {
        const timer = window.setInterval(() => setNow(Date.now()), 1000);
        const poller = window.setInterval(
            () =>
                router.reload({
                    only: ['node', 'servers', 'usage'],
                }),
            10000,
        );

        return () => {
            window.clearInterval(timer);
            window.clearInterval(poller);
        };
    }, []);

    const form = useForm<SettingsForm>({
        name: node.name,
        location_id: node.location.id,
        fqdn: node.fqdn,
        daemon_port: node.daemon_port,
        sftp_port: node.sftp_port,
        use_ssl: node.use_ssl,
        description: node.description ?? '',
        memory_mib: node.memory_mib ?? 0,
        memory_overallocate: node.memory_overallocate ?? 0,
        disk_mib: node.disk_mib ?? 0,
        disk_overallocate: node.disk_overallocate ?? 0,
        maintenance_mode: node.maintenance_mode ?? false,
    });

    const save = (event: React.FormEvent) => {
        event.preventDefault();
        form.patch(update.url(node.id), {
            preserveScroll: true,
            onSuccess: (page) => {
                const flash = (
                    page.props as {
                        flash?: { success?: string; warning?: string };
                    }
                ).flash;
                if (flash?.success) {
                    toast.success(flash.success);
                }
                if (flash?.warning) {
                    toast.info(flash.warning);
                }
            },
            onError: showErrors,
        });
    };

    const system = node.system_info ?? {};

    return (
        <RecordPage
            title={node.name}
            subtitle={node.description || node.fqdn}
            back={{ href: adminNodes.url(), label: 'Nodes' }}
            breadcrumbs={[
                { title: 'Admin', href: '/admin' },
                { title: 'Nodes', href: adminNodes.url() },
                { title: node.name, href: show.url(node.id) },
            ]}
            leading={
                <div className="flex size-12 shrink-0 items-center justify-center rounded-lg bg-muted">
                    <CountryFlagIcon
                        countryName={node.location.country}
                        className="size-6"
                    />
                </div>
            }
            badges={
                <>
                    <span className="flex items-center gap-1.5 rounded-full bg-muted px-2 py-0.5 text-xs font-medium text-foreground">
                        <NodeConnectionIndicator node={node} now={now} />
                        {presence === 'online'
                            ? 'Online'
                            : presence === 'offline'
                              ? 'Offline'
                              : 'Not configured'}
                    </span>
                    {node.maintenance_mode && (
                        <span className="inline-flex items-center gap-1 rounded-full bg-amber-500/10 px-2 py-0.5 text-xs font-medium text-amber-700 dark:text-amber-400">
                            <Construction className="size-3" />
                            Maintenance
                        </span>
                    )}
                </>
            }
            tabs={TABS}
            tab={tab}
            overlays={
                <ConfirmDeleteDialog
                    open={confirmDelete}
                    onOpenChange={setConfirmDelete}
                    title={`Delete ${node.name}?`}
                    description="This can't be undone. A node can only be deleted once it has no servers or transfers."
                    loading={deleting}
                    onConfirm={() => {
                        setDeleting(true);
                        router.delete(destroy.url(node.id), {
                            onError: showErrors,
                            onFinish: () => {
                                setDeleting(false);
                                setConfirmDelete(false);
                            },
                        });
                    }}
                />
            }
        >
            {(active) => (
                <>
                    {active === 'overview' && (
                        <div className="grid gap-4 lg:grid-cols-3">
                            <RecordSection
                                title="Details"
                                className="lg:col-span-2"
                            >
                                <DetailList
                                    items={[
                                        {
                                            label: 'Node ID',
                                            value: `#${node.id}`,
                                        },
                                        {
                                            label: 'Location',
                                            value: `${node.location.name} · ${node.location.country}`,
                                        },
                                        { label: 'FQDN', value: node.fqdn },
                                        {
                                            label: 'Daemon',
                                            value: `${node.use_ssl ? 'https' : 'http'} · port ${node.daemon_port}`,
                                        },
                                        {
                                            label: 'SFTP port',
                                            value: String(node.sftp_port),
                                        },
                                        {
                                            label: 'skyportd',
                                            value:
                                                node.daemon_version ??
                                                'Unknown',
                                        },
                                        {
                                            label: 'Last heartbeat',
                                            value: node.last_seen_at
                                                ? formatRelativeTime(
                                                      node.last_seen_at,
                                                  )
                                                : 'Never',
                                        },
                                        {
                                            label: 'Created',
                                            value: formatDate(
                                                node.created_at,
                                                true,
                                            ),
                                        },
                                    ]}
                                />
                            </RecordSection>
                            <div className="space-y-4">
                                <RecordSection title="Resources">
                                    <div className="space-y-4">
                                        <UsageMeter
                                            label="Memory"
                                            used={usage.memory_mib}
                                            ceiling={usage.memory_ceiling}
                                            limit={node.memory_mib ?? 0}
                                        />
                                        <UsageMeter
                                            label="Disk"
                                            used={usage.disk_mib}
                                            ceiling={usage.disk_ceiling}
                                            limit={node.disk_mib ?? 0}
                                        />
                                        <p className="text-xs text-muted-foreground">
                                            {servers.length} server
                                            {servers.length === 1 ? '' : 's'} on
                                            this node
                                        </p>
                                    </div>
                                </RecordSection>
                                <RecordSection title="Host">
                                    {Object.keys(system).length === 0 ? (
                                        <p className="text-sm text-muted-foreground">
                                            No heartbeat with host details yet.
                                        </p>
                                    ) : (
                                        <DetailList
                                            items={[
                                                ['OS', system.os],
                                                [
                                                    'Kernel',
                                                    system.kernel_version,
                                                ],
                                                ['Architecture', system.arch],
                                                [
                                                    'CPU threads',
                                                    system.cpu_threads,
                                                ],
                                                [
                                                    'Memory',
                                                    typeof system.memory_mb ===
                                                    'number'
                                                        ? mib(system.memory_mb)
                                                        : undefined,
                                                ],
                                                [
                                                    'Docker',
                                                    system.docker_version,
                                                ],
                                                [
                                                    'Containers',
                                                    system.containers_total !==
                                                    undefined
                                                        ? `${system.containers_running ?? 0} running / ${system.containers_total}`
                                                        : undefined,
                                                ],
                                            ]
                                                .filter(
                                                    ([, value]) =>
                                                        value !== undefined,
                                                )
                                                .map(([label, value]) => ({
                                                    label: String(label),
                                                    value: String(value),
                                                }))}
                                        />
                                    )}
                                </RecordSection>
                            </div>
                        </div>
                    )}

                    {active === 'settings' && (
                        <form
                            onSubmit={save}
                            className="grid gap-4 lg:grid-cols-2"
                        >
                            <RecordSection
                                title="Connection"
                                description="Saving pushes the new settings to skyportd at the node's current address."
                            >
                                <NodeFormFields
                                    data={form.data}
                                    setData={form.setData}
                                    errors={form.errors}
                                    locations={locations}
                                />
                            </RecordSection>
                            <div className="space-y-4">
                                <RecordSection
                                    title="Limits"
                                    description="What servers on this node may be given in total. 0 is unlimited; overallocation lets the total go past the limit by a percentage."
                                >
                                    <div className="grid grid-cols-2 gap-4">
                                        {(
                                            [
                                                ['memory_mib', 'Memory (MiB)'],
                                                [
                                                    'memory_overallocate',
                                                    'Memory overallocation (%)',
                                                ],
                                                ['disk_mib', 'Disk (MiB)'],
                                                [
                                                    'disk_overallocate',
                                                    'Disk overallocation (%)',
                                                ],
                                            ] as const
                                        ).map(([field, label]) => (
                                            <div
                                                key={field}
                                                className="grid gap-2"
                                            >
                                                <Label htmlFor={field}>
                                                    {label}
                                                </Label>
                                                <Input
                                                    id={field}
                                                    type="number"
                                                    min={0}
                                                    value={form.data[field]}
                                                    onChange={(event) =>
                                                        form.setData(
                                                            field,
                                                            Number(
                                                                event.target
                                                                    .value,
                                                            ),
                                                        )
                                                    }
                                                />
                                                <InputError
                                                    message={form.errors[field]}
                                                />
                                            </div>
                                        ))}
                                    </div>
                                </RecordSection>
                                <RecordSection title="Operation">
                                    <div className="space-y-4">
                                        <ActionRow
                                            title="Maintenance mode"
                                            description="No new servers or transfers onto this node. Existing servers keep running."
                                        >
                                            <Switch
                                                checked={
                                                    form.data.maintenance_mode
                                                }
                                                onCheckedChange={(checked) =>
                                                    form.setData(
                                                        'maintenance_mode',
                                                        checked,
                                                    )
                                                }
                                            />
                                        </ActionRow>
                                        <div className="grid gap-2">
                                            <Label htmlFor="description">
                                                Description
                                            </Label>
                                            <Input
                                                id="description"
                                                value={form.data.description}
                                                placeholder="Ryzen 9 7950X, Frankfurt"
                                                onChange={(event) =>
                                                    form.setData(
                                                        'description',
                                                        event.target.value,
                                                    )
                                                }
                                            />
                                            <InputError
                                                message={
                                                    form.errors.description
                                                }
                                            />
                                        </div>
                                    </div>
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
                            </div>
                        </form>
                    )}

                    {active === 'allocations' && (
                        <NodeAllocations node={node} />
                    )}

                    {active === 'configuration' && (
                        <ConfigureTab node={node} onUpdateStatus={() => {}} />
                    )}

                    {active === 'servers' && (
                        <RecordSection title={`Servers (${servers.length})`}>
                            {servers.length === 0 ? (
                                <p className="text-sm text-muted-foreground">
                                    No servers on this node yet.
                                </p>
                            ) : (
                                <table className="w-full text-sm">
                                    <thead>
                                        <tr className="text-left text-xs text-muted-foreground">
                                            <th className="pb-2 font-medium">
                                                Name
                                            </th>
                                            <th className="pb-2 font-medium">
                                                Owner
                                            </th>
                                            <th className="pb-2 font-medium">
                                                Memory
                                            </th>
                                            <th className="pb-2 font-medium">
                                                Disk
                                            </th>
                                            <th className="pb-2 font-medium">
                                                Status
                                            </th>
                                        </tr>
                                    </thead>
                                    <tbody className="divide-y divide-border/60">
                                        {servers.map((server) => (
                                            <tr
                                                key={server.id}
                                                onClick={() =>
                                                    router.visit(
                                                        `/admin/servers/${server.id}`,
                                                    )
                                                }
                                                className="cursor-pointer transition-colors hover:bg-muted/40"
                                            >
                                                <td className="py-2.5 font-medium text-foreground">
                                                    <Link
                                                        href={`/admin/servers/${server.id}`}
                                                        onClick={(e) =>
                                                            e.stopPropagation()
                                                        }
                                                        className="hover:underline"
                                                    >
                                                        {server.name}
                                                    </Link>
                                                </td>
                                                <td className="py-2.5">
                                                    <Link
                                                        href={`/admin/users/${server.owner.id}`}
                                                        onClick={(e) =>
                                                            e.stopPropagation()
                                                        }
                                                        className="text-muted-foreground hover:text-foreground"
                                                    >
                                                        {server.owner.name}
                                                    </Link>
                                                </td>
                                                <td className="py-2.5 text-muted-foreground">
                                                    {mib(server.memory_mib)}
                                                </td>
                                                <td className="py-2.5 text-muted-foreground">
                                                    {mib(server.disk_mib)}
                                                </td>
                                                <td className="py-2.5 text-muted-foreground capitalize">
                                                    {server.status.replace(
                                                        '_',
                                                        ' ',
                                                    )}
                                                </td>
                                            </tr>
                                        ))}
                                    </tbody>
                                </table>
                            )}
                        </RecordSection>
                    )}

                    {active === 'danger' && (
                        <RecordSection title="Danger zone">
                            <ActionRow
                                title="Delete node"
                                description={
                                    servers.length > 0
                                        ? `Move or delete its ${servers.length} server${servers.length === 1 ? '' : 's'} first.`
                                        : 'Permanently remove this node from the panel.'
                                }
                            >
                                <Button
                                    variant="destructive"
                                    size="sm"
                                    disabled={servers.length > 0}
                                    onClick={() => setConfirmDelete(true)}
                                >
                                    Delete
                                </Button>
                            </ActionRow>
                        </RecordSection>
                    )}
                </>
            )}
        </RecordPage>
    );
}
