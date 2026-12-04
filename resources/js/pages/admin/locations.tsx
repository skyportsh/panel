import { Head, router, useForm } from '@inertiajs/react';
import { Ellipsis, Plus, Trash2 } from 'lucide-react';
import { useRef, useState } from 'react';
import { LocationFormFields } from '@/components/admin/location-parts';
import type { LocationFormData } from '@/components/admin/location-parts';
import {
    bulkDestroy,
    destroy,
    index as adminLocations,
    show,
    store,
} from '@/routes/admin/locations';
import { ConfirmDeleteDialog, DataTable } from '@/components/admin/data-table';
import type { Column, PaginatedData } from '@/components/admin/data-table';
import { toast } from '@/components/ui/sonner';
import { Button } from '@/components/ui/button';
import {
    Dialog,
    DialogContent,
    DialogDescription,
    DialogHeader,
    DialogTitle,
} from '@/components/ui/dialog';
import {
    DropdownMenu,
    DropdownMenuContent,
    DropdownMenuItem,
    DropdownMenuTrigger,
} from '@/components/ui/dropdown-menu';
import { Spinner } from '@/components/ui/spinner';
import { useDialogState } from '@/hooks/use-dialog-state';
import AdminLayout from '@/layouts/admin/layout';
import AppLayout from '@/layouts/app-layout';
import { formatRelativeTime } from '@/lib/format';
import type { BreadcrumbItem } from '@/types';

type AdminLocation = {
    id: number;
    name: string;
    country: string;
    nodes_count: number;
    created_at: string;
    updated_at: string;
};

type Props = {
    locations: PaginatedData<AdminLocation>;
    filters?: { search?: string };
};

const breadcrumbs: BreadcrumbItem[] = [
    { title: 'Admin', href: '/admin' },
    { title: 'Locations', href: adminLocations.url() },
];

function CreateLocationModal({
    open,
    onClose,
}: {
    open: boolean;
    onClose: () => void;
}) {
    const form = useForm<LocationFormData>({
        name: '',
        country: '',
    });
    const minimumMs = 500;
    const submitStart = useRef(0);
    const [submitting, setSubmitting] = useState(false);

    const submit = (event: React.FormEvent<HTMLFormElement>) => {
        event.preventDefault();
        form.post(store.url(), {
            preserveScroll: true,
            onStart: () => {
                submitStart.current = Date.now();
                setSubmitting(true);
            },
            onFinish: () => {
                const remaining =
                    minimumMs - (Date.now() - submitStart.current);
                setTimeout(() => setSubmitting(false), Math.max(0, remaining));
            },
            onSuccess: () => {
                toast.success('Location created');
                onClose();
            },
            onError: (errors) => {
                Object.values(errors).forEach((message) =>
                    toast.error(message),
                );
            },
        });
    };

    return (
        <Dialog open={open} onOpenChange={(open) => !open && onClose()}>
            <DialogContent className="sm:max-w-md">
                <DialogHeader>
                    <DialogTitle>Create location</DialogTitle>
                    <DialogDescription className="sr-only">
                        Create a new location with a name and country.
                    </DialogDescription>
                </DialogHeader>

                <form onSubmit={submit} className="space-y-4">
                    <LocationFormFields
                        data={form.data}
                        setData={form.setData}
                        errors={form.errors}
                    />

                    <div className="flex justify-end">
                        <Button
                            type="submit"
                            disabled={submitting || form.processing}
                        >
                            {(submitting || form.processing) && <Spinner />}
                            Create location
                        </Button>
                    </div>
                </form>
            </DialogContent>
        </Dialog>
    );
}

export default function Locations({ locations, filters }: Props) {
    const [search, setSearch] = useState(filters?.search ?? '');
    const creatingLocationDialog = useDialogState<boolean>();
    const [deletingLocation, setDeletingLocation] =
        useState<AdminLocation | null>(null);
    const [singleDeleting, setSingleDeleting] = useState(false);

    const navigate = (params: Record<string, string | undefined>) => {
        router.get(adminLocations.url(), params as Record<string, string>, {
            preserveState: true,
            replace: true,
        });
    };

    const handleSearch = (value: string) => {
        setSearch(value);
        navigate({ search: value || undefined });
    };

    const columns: Column<AdminLocation>[] = [
        {
            label: 'Location',
            width: 'w-[42%]',
            render: (location) => (
                <div className="min-w-0">
                    <p className="truncate text-sm font-medium text-foreground">
                        {location.name}
                    </p>
                    <p className="truncate text-xs text-muted-foreground">
                        {location.country}
                    </p>
                </div>
            ),
        },
        {
            label: 'Nodes',
            width: 'w-[18%]',
            render: (location) => (
                <div className="text-sm font-medium text-foreground">
                    {location.nodes_count}
                </div>
            ),
        },
        {
            label: 'Last updated',
            width: 'flex-1',
            render: (location) => (
                <span className="text-xs text-muted-foreground">
                    {formatRelativeTime(location.updated_at)}
                </span>
            ),
        },
    ];

    const rowMenu = (location: AdminLocation) => (
        <DropdownMenu modal={false}>
            <DropdownMenuTrigger asChild>
                <button
                    type="button"
                    className="flex h-7 w-7 cursor-pointer items-center justify-center rounded-md text-muted-foreground opacity-0 transition-all duration-150 ease-out hover:bg-muted hover:text-foreground group-hover:opacity-100 data-[state=open]:opacity-100"
                >
                    <Ellipsis className="h-4 w-4" />
                </button>
            </DropdownMenuTrigger>
            <DropdownMenuContent align="end" className="w-44">
                <DropdownMenuItem
                    className="cursor-pointer"
                    onSelect={() => setDeletingLocation(location)}
                >
                    <Trash2 className="mr-2 h-4 w-4" />
                    Delete
                </DropdownMenuItem>
            </DropdownMenuContent>
        </DropdownMenu>
    );

    return (
        <AppLayout breadcrumbs={breadcrumbs}>
            <Head title="Admin — Locations" />

            <AdminLayout
                title="Locations"
                description="Organize nodes into clean regional groupings."
            >
                <DataTable
                    data={locations}
                    columns={columns}
                    searchValue={search}
                    onSearch={handleSearch}
                    onRowClick={(location) =>
                        router.visit(show.url(location.id))
                    }
                    rowMenu={rowMenu}
                    bulkDeleteUrl={bulkDestroy.url()}
                    entityName="location"
                    emptyMessage="No locations found"
                    actions={
                        <Button
                            size="table"
                            onClick={() => creatingLocationDialog.show(true)}
                        >
                            <Plus className="h-3.5 w-3.5" />
                            Create new
                        </Button>
                    }
                />
            </AdminLayout>

            {creatingLocationDialog.payload ? (
                <CreateLocationModal
                    open={creatingLocationDialog.open}
                    onClose={creatingLocationDialog.hide}
                />
            ) : null}

            <ConfirmDeleteDialog
                open={deletingLocation !== null}
                onOpenChange={(open) => {
                    if (!open) {
                        setDeletingLocation(null);
                    }
                }}
                title={`Delete ${deletingLocation?.name ?? 'location'}?`}
                description="This action cannot be undone. The selected location will be permanently removed."
                loading={singleDeleting}
                onConfirm={() => {
                    if (!deletingLocation) {
                        return;
                    }

                    setSingleDeleting(true);
                    router.delete(destroy.url(deletingLocation.id), {
                        onSuccess: () => {
                            toast.success(`${deletingLocation.name} deleted`);
                            setDeletingLocation(null);
                        },
                        onFinish: () => setSingleDeleting(false),
                    });
                }}
            />
        </AppLayout>
    );
}
