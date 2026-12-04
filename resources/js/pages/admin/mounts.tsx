import { Head, router, useForm } from '@inertiajs/react';
import type { InertiaFormProps } from '@inertiajs/react';
import { Plus } from 'lucide-react';
import { useState } from 'react';
import { DataTable } from '@/components/admin/data-table';
import type { Column, PaginatedData } from '@/components/admin/data-table';
import InputError from '@/components/input-error';
import { Button } from '@/components/ui/button';
import {
    Dialog,
    DialogContent,
    DialogDescription,
    DialogHeader,
    DialogTitle,
} from '@/components/ui/dialog';
import { Input } from '@/components/ui/input';
import { Label } from '@/components/ui/label';
import { Spinner } from '@/components/ui/spinner';
import { Switch } from '@/components/ui/switch';
import AdminLayout from '@/layouts/admin/layout';
import AppLayout from '@/layouts/app-layout';
import { formatRelativeTime } from '@/lib/format';
import { index as adminMounts, show, store } from '@/routes/admin/mounts';
import type { BreadcrumbItem } from '@/types';

export type AdminMount = {
    id: number;
    name: string;
    description: string | null;
    source: string;
    target: string;
    read_only: boolean;
    servers_count: number;
    created_at: string;
    updated_at: string;
};

export type MountFormData = {
    name: string;
    description: string;
    source: string;
    target: string;
    read_only: boolean;
};

type Props = {
    mounts: PaginatedData<AdminMount>;
    filters?: { search?: string };
};

const breadcrumbs: BreadcrumbItem[] = [
    { title: 'Admin', href: '/admin' },
    { title: 'Mounts', href: adminMounts.url() },
];

/** The fields of a mount, shared by the create dialog and the mount's settings tab. */
export function MountFields({
    form,
}: {
    form: InertiaFormProps<MountFormData>;
}) {
    return (
        <>
            <div className="grid gap-2">
                <Label htmlFor="mount-name">Name</Label>
                <Input
                    id="mount-name"
                    value={form.data.name}
                    onChange={(event) =>
                        form.setData('name', event.target.value)
                    }
                    placeholder="Shared maps"
                    required
                />
                <InputError message={form.errors.name} />
            </div>
            <div className="grid gap-2">
                <Label htmlFor="mount-description">Description</Label>
                <Input
                    id="mount-description"
                    value={form.data.description}
                    onChange={(event) =>
                        form.setData('description', event.target.value)
                    }
                    placeholder="Optional"
                />
                <InputError message={form.errors.description} />
            </div>
            <div className="grid gap-2">
                <Label htmlFor="mount-source">Path on the node</Label>
                <Input
                    id="mount-source"
                    value={form.data.source}
                    onChange={(event) =>
                        form.setData('source', event.target.value)
                    }
                    placeholder="/srv/skyport/maps"
                    className="font-mono"
                    required
                />
                <p className="text-xs text-muted-foreground">
                    Nodes only mount paths inside a directory listed under{' '}
                    <code className="font-mono">docker.allowed_mounts</code> in
                    their skyportd config.
                </p>
                <InputError message={form.errors.source} />
            </div>
            <div className="grid gap-2">
                <Label htmlFor="mount-target">Path in the container</Label>
                <Input
                    id="mount-target"
                    value={form.data.target}
                    onChange={(event) =>
                        form.setData('target', event.target.value)
                    }
                    placeholder="/mnt/maps"
                    className="font-mono"
                    required
                />
                <InputError message={form.errors.target} />
            </div>
            <div className="flex items-start justify-between gap-4 rounded-lg border border-border/70 px-3 py-2.5">
                <div>
                    <Label htmlFor="mount-read-only">Read only</Label>
                    <p className="text-xs text-muted-foreground">
                        Servers can read the files but not change them.
                    </p>
                </div>
                <Switch
                    id="mount-read-only"
                    checked={form.data.read_only}
                    onCheckedChange={(checked) =>
                        form.setData('read_only', checked)
                    }
                />
            </div>
        </>
    );
}

function CreateMountModal({ onClose }: { onClose: () => void }) {
    const form = useForm<MountFormData>({
        name: '',
        description: '',
        source: '',
        target: '',
        read_only: true,
    });

    return (
        <Dialog open onOpenChange={(next) => !next && onClose()}>
            <DialogContent className="sm:max-w-lg">
                <DialogHeader>
                    <DialogTitle>Create mount</DialogTitle>
                    <DialogDescription>
                        A directory on the node that servers can see inside
                        their container, such as shared maps or plugins.
                    </DialogDescription>
                </DialogHeader>

                <form
                    onSubmit={(event) => {
                        event.preventDefault();
                        form.post(store.url());
                    }}
                    className="space-y-4"
                >
                    <MountFields form={form} />
                    <div className="flex justify-end">
                        <Button type="submit" disabled={form.processing}>
                            {form.processing && <Spinner />}
                            Create mount
                        </Button>
                    </div>
                </form>
            </DialogContent>
        </Dialog>
    );
}

export default function Mounts({ mounts, filters }: Props) {
    const [search, setSearch] = useState(filters?.search ?? '');
    const [creating, setCreating] = useState(false);

    const columns: Column<AdminMount>[] = [
        {
            label: 'Mount',
            width: 'w-[30%]',
            render: (mount) => (
                <div className="min-w-0">
                    <p className="truncate text-sm font-medium text-foreground">
                        {mount.name}
                    </p>
                    <p className="truncate text-xs text-muted-foreground">
                        {mount.description || 'No description'}
                    </p>
                </div>
            ),
        },
        {
            label: 'Paths',
            width: 'w-[35%]',
            render: (mount) => (
                <div className="min-w-0 font-mono text-xs">
                    <p className="truncate text-foreground">{mount.source}</p>
                    <p className="truncate text-muted-foreground">
                        → {mount.target}
                    </p>
                </div>
            ),
        },
        {
            label: 'Access',
            width: 'w-[12%]',
            render: (mount) => (
                <span className="text-xs text-muted-foreground">
                    {mount.read_only ? 'Read only' : 'Read & write'}
                </span>
            ),
        },
        {
            label: 'Servers',
            width: 'w-[10%]',
            render: (mount) => (
                <span className="text-sm font-medium text-foreground">
                    {mount.servers_count}
                </span>
            ),
        },
        {
            label: 'Last updated',
            width: 'flex-1',
            render: (mount) => (
                <span className="text-xs text-muted-foreground">
                    {formatRelativeTime(mount.updated_at)}
                </span>
            ),
        },
    ];

    return (
        <AppLayout breadcrumbs={breadcrumbs}>
            <Head title="Admin — Mounts" />

            <AdminLayout
                title="Mounts"
                description="Directories on a node that servers can use inside their containers. Attach a mount to a server from the server's Mounts tab."
            >
                <DataTable
                    data={mounts}
                    columns={columns}
                    searchValue={search}
                    onSearch={(value) => {
                        setSearch(value);
                        router.get(
                            adminMounts.url(),
                            value ? { search: value } : {},
                            { preserveState: true, replace: true },
                        );
                    }}
                    onRowClick={(mount) => router.visit(show.url(mount.id))}
                    entityName="mount"
                    emptyMessage="No mounts yet"
                    actions={
                        <Button size="table" onClick={() => setCreating(true)}>
                            <Plus className="h-3.5 w-3.5" />
                            Create new
                        </Button>
                    }
                />
            </AdminLayout>

            {creating && (
                <CreateMountModal onClose={() => setCreating(false)} />
            )}
        </AppLayout>
    );
}
