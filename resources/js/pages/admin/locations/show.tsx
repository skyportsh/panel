import { Link, router, useForm } from '@inertiajs/react';
import { Construction } from 'lucide-react';
import { useState } from 'react';
import { LocationFormFields } from '@/components/admin/location-parts';
import type { LocationFormData } from '@/components/admin/location-parts';
import {
    ActionRow,
    DetailList,
    RecordPage,
    RecordSection,
} from '@/components/admin/record-page';
import { ConfirmDeleteDialog } from '@/components/admin/data-table';
import { CountryFlagIcon } from '@/components/country-flag';
import { Button } from '@/components/ui/button';
import { toast } from '@/components/ui/sonner';
import { Spinner } from '@/components/ui/spinner';
import { formatDate, formatRelativeTime } from '@/lib/format';
import { show as showNode } from '@/routes/admin/nodes';
import {
    destroy,
    index as adminLocations,
    show,
    update,
} from '@/routes/admin/locations';

type Location = {
    id: number;
    name: string;
    country: string;
    nodes_count: number;
    servers_count: number;
    created_at: string;
    updated_at: string;
};

type LocationNode = {
    id: number;
    name: string;
    fqdn: string;
    maintenance_mode: boolean;
    memory_mib: number;
    disk_mib: number;
    servers_count: number;
    memory_allocated_mib: number;
};

type Props = {
    location: Location;
    nodes: LocationNode[];
    tab: string;
};

const TABS = [
    { id: 'overview', label: 'Overview' },
    { id: 'settings', label: 'Settings' },
    { id: 'nodes', label: 'Nodes' },
    { id: 'danger', label: 'Danger' },
];

function mib(value: number): string {
    return value >= 1024
        ? `${(value / 1024).toLocaleString(undefined, { maximumFractionDigits: 1 })} GiB`
        : `${value} MiB`;
}

function showErrors(errors: Record<string, string>) {
    Object.values(errors).forEach((message) => toast.error(message));
}

function NodeTable({ nodes }: { nodes: LocationNode[] }) {
    if (nodes.length === 0) {
        return (
            <p className="text-sm text-muted-foreground">
                No nodes are in this location yet.
            </p>
        );
    }

    return (
        <table className="w-full text-sm">
            <thead>
                <tr className="text-left text-xs text-muted-foreground">
                    <th className="pb-2 font-medium">Node</th>
                    <th className="pb-2 font-medium">Servers</th>
                    <th className="pb-2 font-medium">Memory allocated</th>
                    <th className="pb-2 font-medium">Status</th>
                </tr>
            </thead>
            <tbody className="divide-y divide-border/60">
                {nodes.map((node) => (
                    <tr key={node.id}>
                        <td className="py-2.5">
                            <Link
                                href={showNode.url(node.id)}
                                className="font-medium text-foreground hover:underline"
                            >
                                {node.name}
                            </Link>
                            <p className="font-mono text-xs text-muted-foreground">
                                {node.fqdn}
                            </p>
                        </td>
                        <td className="py-2.5 text-muted-foreground">
                            {node.servers_count}
                        </td>
                        <td className="py-2.5 text-muted-foreground">
                            {mib(node.memory_allocated_mib)}
                            {node.memory_mib > 0 && (
                                <> of {mib(node.memory_mib)}</>
                            )}
                        </td>
                        <td className="py-2.5">
                            {node.maintenance_mode ? (
                                <span className="inline-flex items-center gap-1 rounded-full bg-amber-500/10 px-2 py-0.5 text-xs font-medium text-amber-700 dark:text-amber-400">
                                    <Construction className="size-3" />
                                    Maintenance
                                </span>
                            ) : (
                                <span className="rounded-full bg-emerald-500/10 px-2 py-0.5 text-xs font-medium text-emerald-700 dark:text-emerald-400">
                                    Accepting servers
                                </span>
                            )}
                        </td>
                    </tr>
                ))}
            </tbody>
        </table>
    );
}

export default function ShowLocation({ location, nodes, tab }: Props) {
    const [deleting, setDeleting] = useState(false);
    const [working, setWorking] = useState(false);
    const form = useForm<LocationFormData>({
        name: location.name,
        country: location.country,
    });
    const inUse = location.servers_count > 0;

    const submit = (event: React.FormEvent<HTMLFormElement>) => {
        event.preventDefault();
        form.patch(update.url(location.id), {
            preserveScroll: true,
            onSuccess: () => toast.success('Location updated'),
            onError: showErrors,
        });
    };

    return (
        <RecordPage
            title={location.name}
            subtitle={location.country}
            back={{ href: adminLocations.url(), label: 'Locations' }}
            breadcrumbs={[
                { title: 'Admin', href: '/admin' },
                { title: 'Locations', href: adminLocations.url() },
                { title: location.name, href: show.url(location.id) },
            ]}
            leading={
                <div className="flex size-12 shrink-0 items-center justify-center rounded-lg bg-muted">
                    <CountryFlagIcon
                        countryName={location.country}
                        className="size-6"
                    />
                </div>
            }
            tabs={TABS}
            tab={tab}
            overlays={
                <ConfirmDeleteDialog
                    open={deleting}
                    onOpenChange={setDeleting}
                    title={`Delete ${location.name}?`}
                    description={`This can't be undone. The location${location.nodes_count > 0 ? ` and its ${location.nodes_count} node${location.nodes_count === 1 ? '' : 's'}` : ''} will be permanently removed.`}
                    loading={working}
                    onConfirm={() => {
                        setWorking(true);
                        router.delete(destroy.url(location.id), {
                            onSuccess: () => setDeleting(false),
                            onError: showErrors,
                            onFinish: () => setWorking(false),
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
                                title="Location"
                                className="lg:col-span-2"
                            >
                                <DetailList
                                    items={[
                                        {
                                            label: 'Location ID',
                                            value: `#${location.id}`,
                                        },
                                        { label: 'Name', value: location.name },
                                        {
                                            label: 'Country',
                                            value: location.country,
                                        },
                                        {
                                            label: 'Created',
                                            value: formatDate(
                                                location.created_at,
                                                true,
                                            ),
                                        },
                                        {
                                            label: 'Last updated',
                                            value: formatRelativeTime(
                                                location.updated_at,
                                            ),
                                        },
                                    ]}
                                />
                            </RecordSection>
                            <div className="space-y-4">
                                <RecordSection title="Nodes">
                                    <p className="text-3xl font-semibold text-foreground">
                                        {location.nodes_count}
                                    </p>
                                    <p className="mt-1 text-xs text-muted-foreground">
                                        {
                                            nodes.filter(
                                                (node) => node.maintenance_mode,
                                            ).length
                                        }{' '}
                                        in maintenance
                                    </p>
                                </RecordSection>
                                <RecordSection title="Servers">
                                    <p className="text-3xl font-semibold text-foreground">
                                        {location.servers_count}
                                    </p>
                                    <p className="mt-1 text-xs text-muted-foreground">
                                        Across every node here
                                    </p>
                                </RecordSection>
                            </div>
                        </div>
                    )}

                    {active === 'settings' && (
                        <RecordSection
                            title="Details"
                            description="The name and country shown wherever nodes are grouped by location."
                            className="max-w-xl"
                        >
                            <form onSubmit={submit} className="space-y-4">
                                <LocationFormFields
                                    data={form.data}
                                    setData={form.setData}
                                    errors={form.errors}
                                />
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
                        </RecordSection>
                    )}

                    {active === 'nodes' && (
                        <RecordSection title={`Nodes (${nodes.length})`}>
                            <NodeTable nodes={nodes} />
                        </RecordSection>
                    )}

                    {active === 'danger' && (
                        <RecordSection title="Danger zone">
                            <ActionRow
                                title="Delete location"
                                description={
                                    inUse
                                        ? `Its nodes still run ${location.servers_count} server${location.servers_count === 1 ? '' : 's'}. Move or delete them first.`
                                        : 'Permanently remove this location and any nodes in it.'
                                }
                            >
                                <Button
                                    variant="destructive"
                                    size="sm"
                                    disabled={inUse}
                                    onClick={() => setDeleting(true)}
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
