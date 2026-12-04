import { Link, router, useForm } from '@inertiajs/react';
import { HardDrive } from 'lucide-react';
import { useState } from 'react';
import { ConfirmDeleteDialog } from '@/components/admin/data-table';
import {
    ActionRow,
    DetailList,
    RecordPage,
    RecordSection,
} from '@/components/admin/record-page';
import { Button } from '@/components/ui/button';
import { toast } from '@/components/ui/sonner';
import { Spinner } from '@/components/ui/spinner';
import { formatDate, formatRelativeTime } from '@/lib/format';
import {
    destroy,
    index as adminMounts,
    show,
    update,
} from '@/routes/admin/mounts';
import { show as showServer } from '@/routes/admin/servers';
import { destroy as detachMount } from '@/routes/admin/servers/mounts';
import { MountFields } from '../mounts';
import type { AdminMount, MountFormData } from '../mounts';

type MountServer = {
    id: number;
    name: string;
    node: string;
    status: string;
};

type Props = {
    mount: AdminMount;
    servers: MountServer[];
    tab: string;
};

const TABS = [
    { id: 'overview', label: 'Overview' },
    { id: 'settings', label: 'Settings' },
    { id: 'servers', label: 'Servers' },
    { id: 'danger', label: 'Danger' },
];

function showErrors(errors: Record<string, string>) {
    Object.values(errors).forEach((message) => toast.error(message));
}

export default function ShowMount({ mount, servers, tab }: Props) {
    const [deleting, setDeleting] = useState(false);
    const [working, setWorking] = useState(false);
    const form = useForm<MountFormData>({
        name: mount.name,
        description: mount.description ?? '',
        source: mount.source,
        target: mount.target,
        read_only: mount.read_only,
    });

    return (
        <RecordPage
            title={mount.name}
            subtitle={mount.description || undefined}
            back={{ href: adminMounts.url(), label: 'Mounts' }}
            breadcrumbs={[
                { title: 'Admin', href: '/admin' },
                { title: 'Mounts', href: adminMounts.url() },
                { title: mount.name, href: show.url(mount.id) },
            ]}
            leading={
                <div className="flex size-12 shrink-0 items-center justify-center rounded-lg bg-muted">
                    <HardDrive className="size-6 text-muted-foreground" />
                </div>
            }
            badges={
                <span className="rounded-full bg-muted px-2 py-0.5 text-xs font-medium text-muted-foreground">
                    {mount.read_only ? 'Read only' : 'Read & write'}
                </span>
            }
            tabs={TABS}
            tab={tab}
            overlays={
                <ConfirmDeleteDialog
                    open={deleting}
                    onOpenChange={setDeleting}
                    title={`Delete ${mount.name}?`}
                    description={
                        servers.length > 0
                            ? `It is detached from ${servers.length} server${servers.length === 1 ? '' : 's'}, which stop seeing it when they next start. The files on the node are left alone.`
                            : 'The files on the node are left alone.'
                    }
                    loading={working}
                    onConfirm={() => {
                        setWorking(true);
                        router.delete(destroy.url(mount.id), {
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
                                title="Mount"
                                className="lg:col-span-2"
                            >
                                <DetailList
                                    items={[
                                        {
                                            label: 'Mount ID',
                                            value: `#${mount.id}`,
                                        },
                                        {
                                            label: 'Path on the node',
                                            value: (
                                                <code className="font-mono text-xs">
                                                    {mount.source}
                                                </code>
                                            ),
                                        },
                                        {
                                            label: 'Path in the container',
                                            value: (
                                                <code className="font-mono text-xs">
                                                    {mount.target}
                                                </code>
                                            ),
                                        },
                                        {
                                            label: 'Access',
                                            value: mount.read_only
                                                ? 'Read only'
                                                : 'Read & write',
                                        },
                                        {
                                            label: 'Created',
                                            value: formatDate(
                                                mount.created_at,
                                                true,
                                            ),
                                        },
                                        {
                                            label: 'Last updated',
                                            value: formatRelativeTime(
                                                mount.updated_at,
                                            ),
                                        },
                                    ]}
                                />
                            </RecordSection>
                            <div className="space-y-4">
                                <RecordSection title="Servers">
                                    <p className="text-3xl font-semibold text-foreground">
                                        {servers.length}
                                    </p>
                                    <p className="mt-1 text-xs text-muted-foreground">
                                        Using this mount
                                    </p>
                                </RecordSection>
                                <RecordSection title="On the node">
                                    <p className="text-xs text-muted-foreground">
                                        A node only mounts this if the path is
                                        inside one of the directories in its{' '}
                                        <code className="font-mono">
                                            docker.allowed_mounts
                                        </code>{' '}
                                        setting. Refused mounts are reported in
                                        the server's console when it starts.
                                    </p>
                                </RecordSection>
                            </div>
                        </div>
                    )}

                    {active === 'settings' && (
                        <RecordSection
                            title="Details"
                            description="Servers using this mount pick up changes when they next start."
                            className="max-w-xl"
                        >
                            <form
                                onSubmit={(event) => {
                                    event.preventDefault();
                                    form.patch(update.url(mount.id), {
                                        preserveScroll: true,
                                        onError: showErrors,
                                    });
                                }}
                                className="space-y-4"
                            >
                                <MountFields form={form} />
                                <div className="flex justify-end">
                                    <Button
                                        type="submit"
                                        disabled={
                                            form.processing || !form.isDirty
                                        }
                                    >
                                        {form.processing && <Spinner />}
                                        Save changes
                                    </Button>
                                </div>
                            </form>
                        </RecordSection>
                    )}

                    {active === 'servers' && (
                        <RecordSection
                            title={`Servers using this mount (${servers.length})`}
                            description="Attach this mount to more servers from each server's Mounts tab."
                        >
                            {servers.length === 0 ? (
                                <p className="text-sm text-muted-foreground">
                                    No servers use this mount yet.
                                </p>
                            ) : (
                                <table className="w-full text-sm">
                                    <thead>
                                        <tr className="text-left text-xs text-muted-foreground">
                                            <th className="pb-2 font-medium">
                                                Server
                                            </th>
                                            <th className="pb-2 font-medium">
                                                Node
                                            </th>
                                            <th className="pb-2" />
                                        </tr>
                                    </thead>
                                    <tbody className="divide-y divide-border/60">
                                        {servers.map((server) => (
                                            <tr key={server.id}>
                                                <td className="py-2.5">
                                                    <Link
                                                        href={showServer.url(
                                                            server.id,
                                                        )}
                                                        className="font-medium text-foreground hover:underline"
                                                    >
                                                        {server.name}
                                                    </Link>
                                                </td>
                                                <td className="py-2.5 text-muted-foreground">
                                                    {server.node}
                                                </td>
                                                <td className="py-2.5 text-right">
                                                    <Button
                                                        variant="ghost"
                                                        size="sm"
                                                        onClick={() =>
                                                            router.delete(
                                                                detachMount.url(
                                                                    {
                                                                        server: server.id,
                                                                        mount: mount.id,
                                                                    },
                                                                ),
                                                                {
                                                                    preserveScroll: true,
                                                                    onError:
                                                                        showErrors,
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
                    )}

                    {active === 'danger' && (
                        <RecordSection title="Danger zone">
                            <ActionRow
                                title="Delete mount"
                                description="Detach it from every server and remove it. The files on the node are left alone."
                            >
                                <Button
                                    variant="destructive"
                                    size="sm"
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
