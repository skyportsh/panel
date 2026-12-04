import { Head, router, useForm } from '@inertiajs/react';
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
import { toast } from '@/components/ui/sonner';
import { Spinner } from '@/components/ui/spinner';
import AdminLayout from '@/layouts/admin/layout';
import AppLayout from '@/layouts/app-layout';
import { formatRelativeTime } from '@/lib/format';
import { index as adminCargo } from '@/routes/admin/cargo';
import {
    index as adminCargoBays,
    show,
    store,
} from '@/routes/admin/cargo-bays';
import type { BreadcrumbItem } from '@/types';

export type AdminCargoBay = {
    id: number;
    name: string;
    description: string | null;
    depot_category: string | null;
    cargo_count: number;
    created_at: string;
    updated_at: string;
};

type Props = {
    bays: PaginatedData<AdminCargoBay>;
    unfiled: number;
    filters?: { search?: string };
};

const breadcrumbs: BreadcrumbItem[] = [
    { title: 'Admin', href: '/admin' },
    { title: 'Cargo Bays', href: adminCargoBays.url() },
];

function CreateBayModal({
    open,
    onClose,
}: {
    open: boolean;
    onClose: () => void;
}) {
    const form = useForm({ name: '', description: '' });

    return (
        <Dialog open={open} onOpenChange={(next) => !next && onClose()}>
            <DialogContent className="sm:max-w-md">
                <DialogHeader>
                    <DialogTitle>Create cargo bay</DialogTitle>
                    <DialogDescription>
                        A bay groups related cargo, such as every Minecraft
                        server type.
                    </DialogDescription>
                </DialogHeader>

                <form
                    onSubmit={(event) => {
                        event.preventDefault();
                        form.post(store.url(), {
                            onError: (errors) =>
                                Object.values(errors).forEach((message) =>
                                    toast.error(message),
                                ),
                        });
                    }}
                    className="space-y-4"
                >
                    <div className="grid gap-2">
                        <Label htmlFor="bay-name">Name</Label>
                        <Input
                            id="bay-name"
                            value={form.data.name}
                            onChange={(event) =>
                                form.setData('name', event.target.value)
                            }
                            placeholder="Minecraft"
                            required
                        />
                        <InputError message={form.errors.name} />
                    </div>
                    <div className="grid gap-2">
                        <Label htmlFor="bay-description">Description</Label>
                        <Input
                            id="bay-description"
                            value={form.data.description}
                            onChange={(event) =>
                                form.setData('description', event.target.value)
                            }
                            placeholder="Optional"
                        />
                        <InputError message={form.errors.description} />
                    </div>
                    <div className="flex justify-end">
                        <Button type="submit" disabled={form.processing}>
                            {form.processing && <Spinner />}
                            Create bay
                        </Button>
                    </div>
                </form>
            </DialogContent>
        </Dialog>
    );
}

export default function CargoBays({ bays, unfiled, filters }: Props) {
    const [search, setSearch] = useState(filters?.search ?? '');
    const [creating, setCreating] = useState(false);

    const columns: Column<AdminCargoBay>[] = [
        {
            label: 'Bay',
            width: 'w-[50%]',
            render: (bay) => (
                <div className="min-w-0">
                    <p className="truncate text-sm font-medium text-foreground">
                        {bay.name}
                    </p>
                    <p className="truncate text-xs text-muted-foreground">
                        {bay.description || 'No description'}
                    </p>
                </div>
            ),
        },
        {
            label: 'Cargo',
            width: 'w-[15%]',
            render: (bay) => (
                <span className="text-sm font-medium text-foreground">
                    {bay.cargo_count}
                </span>
            ),
        },
        {
            label: 'Depot',
            width: 'w-[15%]',
            render: (bay) =>
                bay.depot_category ? (
                    <span className="inline-flex rounded-full bg-brand/12 px-2 py-1 text-xs font-medium text-brand dark:text-[#ff8a6b]">
                        Fed by depot
                    </span>
                ) : (
                    <span className="text-xs text-muted-foreground">—</span>
                ),
        },
        {
            label: 'Last updated',
            width: 'flex-1',
            render: (bay) => (
                <span className="text-xs text-muted-foreground">
                    {formatRelativeTime(bay.updated_at)}
                </span>
            ),
        },
    ];

    return (
        <AppLayout breadcrumbs={breadcrumbs}>
            <Head title="Admin — Cargo Bays" />

            <AdminLayout
                title="Cargo Bays"
                description="Group cargo so related server types sit together. Depot installs are filed into the bay for their category automatically."
            >
                {unfiled > 0 && (
                    <div className="mb-4 flex items-center justify-between gap-4 rounded-lg border border-border/70 bg-muted/40 px-4 py-3 text-sm">
                        <p className="text-muted-foreground">
                            <span className="font-medium text-foreground">
                                {unfiled} cargo
                            </span>{' '}
                            {unfiled === 1 ? "isn't" : "aren't"} in a bay yet.
                            Open a bay to add them.
                        </p>
                        <Button
                            variant="ghost"
                            size="sm"
                            onClick={() => router.visit(adminCargo.url())}
                        >
                            View cargo
                        </Button>
                    </div>
                )}

                <DataTable
                    data={bays}
                    columns={columns}
                    searchValue={search}
                    onSearch={(value) => {
                        setSearch(value);
                        router.get(
                            adminCargoBays.url(),
                            value ? { search: value } : {},
                            { preserveState: true, replace: true },
                        );
                    }}
                    onRowClick={(bay) => router.visit(show.url(bay.id))}
                    entityName="bay"
                    emptyMessage="No cargo bays yet"
                    actions={
                        <Button size="table" onClick={() => setCreating(true)}>
                            <Plus className="h-3.5 w-3.5" />
                            Create new
                        </Button>
                    }
                />
            </AdminLayout>

            {creating && (
                <CreateBayModal
                    open={creating}
                    onClose={() => setCreating(false)}
                />
            )}
        </AppLayout>
    );
}
