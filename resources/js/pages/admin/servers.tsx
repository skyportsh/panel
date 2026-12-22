import { Head, router, useForm } from '@inertiajs/react';
import { Ellipsis, Plus, Trash2 } from 'lucide-react';
import { useEffect, useMemo, useRef, useState } from 'react';
import type { Column, PaginatedData } from '@/components/admin/data-table';
import { ConfirmDeleteDialog, DataTable } from '@/components/admin/data-table';
import {
    automaticImage,
    hasFailureWarning,
    ServerFormFields,
} from '@/components/admin/server-parts';
import type {
    AdminServer,
    AllocationOption,
    CargoOption,
    CreateServerFormData,
    ServerFieldSetter,
    NodeOption,
    UserOption,
} from '@/components/admin/server-parts';
import {
    ServerVariableFields,
    variableValues,
} from '@/components/admin/server-variable-fields';
import InputError from '@/components/input-error';
import type { ServerSort } from '@/components/server-sort-select';
import {
    persistServerSort,
    ServerSortSelect,
} from '@/components/server-sort-select';
import { Button } from '@/components/ui/button';
import {
    Dialog,
    DialogContent,
    DialogHeader,
    DialogTitle,
} from '@/components/ui/dialog';
import {
    DropdownMenu,
    DropdownMenuContent,
    DropdownMenuItem,
    DropdownMenuTrigger,
} from '@/components/ui/dropdown-menu';
import { Label } from '@/components/ui/label';
import {
    Select,
    SelectContent,
    SelectItem,
    SelectTrigger,
    SelectValue,
} from '@/components/ui/select';
import { toast } from '@/components/ui/sonner';
import { Spinner } from '@/components/ui/spinner';
import { useFlashWarning } from '@/hooks/use-flash-warning';
import AdminLayout from '@/layouts/admin/layout';
import AppLayout from '@/layouts/app-layout';
import {
    index as adminServers,
    show,
    bulkDestroy,
    destroy,
    store,
} from '@/routes/admin/servers';
import type { BreadcrumbItem } from '@/types';

type Props = {
    servers: PaginatedData<AdminServer>;
    users: UserOption[];
    nodes: NodeOption[];
    allocations: AllocationOption[];
    cargo: CargoOption[];
    filters: { search: string; sort: ServerSort };
};
const breadcrumbs: BreadcrumbItem[] = [
    { title: 'Admin', href: '/admin' },
    { title: 'Servers', href: adminServers.url() },
];
const adminServerSortCookieName = 'admin_server_sort';
function CreateServerModal({
    users,
    nodes,
    allocations,
    cargo,
    onClose,
}: {
    users: UserOption[];
    nodes: NodeOption[];
    allocations: AllocationOption[];
    cargo: CargoOption[];
    onClose: () => void;
}) {
    const form = useForm<CreateServerFormData>({
        name: '',
        user_id: users[0]?.id ?? '',
        node_id: nodes[0]?.id ?? '',
        cargo_id: cargo[0]?.id ?? '',
        allocation_id: '',
        memory_mib: 2048,
        cpu_limit: 100,
        cpu_pinning: '',
        io_weight: 500,
        disk_mib: 10240,
        backup_limit: 0,
        allocation_limit: '',
        database_limit: 0,
        skip_install_script: false,
        docker_image: '',
        variables: variableValues(cargo[0]?.variables ?? []),
    });
    const selectedCargo = cargo.find((item) => item.id === form.data.cargo_id);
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
                toast.success('Server created');
                onClose();
            },
            onError: (errors) => {
                Object.values(errors).forEach((message) => {
                    toast.error(message);
                });
            },
        });
    };

    return (
        <Dialog open onOpenChange={(open) => !open && onClose()}>
            <DialogContent className="max-h-[90vh] overflow-y-auto sm:max-w-2xl">
                <DialogHeader>
                    <DialogTitle>Create server</DialogTitle>
                </DialogHeader>

                <form onSubmit={submit} className="space-y-4">
                    <ServerFormFields
                        data={form.data}
                        setData={(key, value) => {
                            (form.setData as ServerFieldSetter)(key, value);

                            if (key === 'cargo_id') {
                                const next = cargo.find(
                                    (item) => item.id === value,
                                );
                                form.setData('docker_image', '');
                                form.setData(
                                    'variables',
                                    variableValues(next?.variables ?? []),
                                );
                            }
                        }}
                        errors={form.errors}
                        users={users}
                        nodes={nodes}
                        allocations={allocations}
                        cargo={cargo}
                    />

                    {selectedCargo && selectedCargo.docker_images.length > 0 ? (
                        <div className="grid gap-2">
                            <Label htmlFor="server-docker-image">
                                Docker image
                            </Label>
                            <Select
                                value={form.data.docker_image || automaticImage}
                                onValueChange={(value) =>
                                    form.setData(
                                        'docker_image',
                                        value === automaticImage ? '' : value,
                                    )
                                }
                            >
                                <SelectTrigger id="server-docker-image">
                                    <SelectValue />
                                </SelectTrigger>
                                <SelectContent>
                                    <SelectItem value={automaticImage}>
                                        Automatic
                                    </SelectItem>
                                    {selectedCargo.docker_images.map(
                                        (option) => (
                                            <SelectItem
                                                key={option.label}
                                                value={option.image}
                                            >
                                                {option.label}
                                            </SelectItem>
                                        ),
                                    )}
                                </SelectContent>
                            </Select>
                            <InputError message={form.errors.docker_image} />
                        </div>
                    ) : null}

                    <ServerVariableFields
                        variables={selectedCargo?.variables ?? []}
                        values={form.data.variables}
                        errors={form.errors}
                        onChange={(values) => form.setData('variables', values)}
                    />

                    <div className="flex justify-end">
                        <Button
                            type="submit"
                            disabled={submitting || form.processing}
                        >
                            {(submitting || form.processing) && <Spinner />}
                            Create server
                        </Button>
                    </div>
                </form>
            </DialogContent>
        </Dialog>
    );
}

export default function Servers({
    servers,
    users,
    nodes,
    allocations,
    cargo,
    filters,
}: Props) {
    useFlashWarning();

    const [search, setSearch] = useState(filters.search);
    const [sort, setSort] = useState<ServerSort>(
        filters.sort ?? 'created_desc',
    );
    const [creatingServer, setCreatingServer] = useState(false);
    const [deletingServer, setDeletingServer] = useState<AdminServer | null>(
        null,
    );
    const [singleDeleting, setSingleDeleting] = useState(false);

    useEffect(() => {
        router.reload({ only: ['allocations', 'nodes', 'users', 'cargo'] });
    }, []);

    useEffect(() => {
        setSearch(filters.search);
    }, [filters.search]);

    useEffect(() => {
        const nextSort = filters.sort ?? 'created_desc';
        setSort(nextSort);
        persistServerSort(adminServerSortCookieName, nextSort);
    }, [filters.sort]);

    const navigate = (params: Record<string, string | undefined>) => {
        router.get(adminServers.url(), params as Record<string, string>, {
            preserveState: true,
            replace: true,
        });
    };

    const handleSearch = (value: string) => {
        setSearch(value);
        navigate({
            search: value || undefined,
            sort: sort === 'created_desc' ? undefined : sort,
        });
    };

    const handleSort = (nextSort: ServerSort) => {
        setSort(nextSort);
        persistServerSort(adminServerSortCookieName, nextSort);
        router.flushAll();
        navigate({
            search: search || undefined,
            sort: nextSort === 'created_desc' ? undefined : nextSort,
        });
    };

    const hasActiveTransfer = useMemo(
        () =>
            servers.data.some(
                (server) =>
                    server.status === 'transferring' ||
                    Boolean(server.transfer?.is_active),
            ),
        [servers.data],
    );

    useEffect(() => {
        if (!hasActiveTransfer) {
            return;
        }

        const poller = window.setInterval(() => {
            router.reload({ only: ['servers', 'allocations'] });
        }, 3000);

        return () => window.clearInterval(poller);
    }, [hasActiveTransfer]);

    const columns: Column<AdminServer>[] = [
        {
            label: 'Server',
            width: 'w-[34%]',
            render: (server) => (
                <div className="min-w-0">
                    <p className="truncate text-sm font-medium text-foreground">
                        {server.name}
                    </p>
                    <p className="truncate text-xs text-muted-foreground">
                        #{server.id}
                    </p>
                </div>
            ),
        },
        {
            label: 'User',
            width: 'w-[24%]',
            render: (server) => (
                <div className="min-w-0">
                    <p className="truncate text-sm text-foreground">
                        {server.user.name}
                    </p>
                    <p className="truncate text-xs text-muted-foreground">
                        {server.user.email}
                    </p>
                </div>
            ),
        },
        {
            label: 'Node / Cargo',
            width: 'flex-1 min-w-0',
            render: (server) => (
                <div className="text-xs text-muted-foreground">
                    <p>{server.node.name}</p>
                    <p>{server.cargo.name}</p>
                </div>
            ),
        },
    ];

    const rowMenu = (server: AdminServer) => (
        <DropdownMenu>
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
                    onSelect={() => setDeletingServer(server)}
                >
                    <Trash2 className="mr-2 h-4 w-4" />
                    Delete
                </DropdownMenuItem>
            </DropdownMenuContent>
        </DropdownMenu>
    );

    return (
        <AppLayout breadcrumbs={breadcrumbs}>
            <Head title="Admin — Servers" />

            <AdminLayout
                title="Servers"
                description="Manage all servers that are available on the system."
            >
                <DataTable
                    data={servers}
                    columns={columns}
                    searchValue={search}
                    onSearch={handleSearch}
                    onRowClick={(server) => router.visit(show.url(server.id))}
                    rowMenu={rowMenu}
                    bulkDeleteUrl={bulkDestroy.url()}
                    entityName="server"
                    emptyMessage="No servers found"
                    actions={
                        <>
                            <ServerSortSelect
                                value={sort}
                                onChange={handleSort}
                            />
                            <Button
                                size="table"
                                onClick={() => setCreatingServer(true)}
                            >
                                <Plus className="h-3.5 w-3.5" />
                                Create new
                            </Button>
                        </>
                    }
                />
            </AdminLayout>

            {creatingServer ? (
                <CreateServerModal
                    users={users}
                    nodes={nodes}
                    allocations={allocations}
                    cargo={cargo}
                    onClose={() => setCreatingServer(false)}
                />
            ) : null}

            <ConfirmDeleteDialog
                open={deletingServer !== null}
                onOpenChange={(open) => {
                    if (!open) {
                        setDeletingServer(null);
                    }
                }}
                title={`Delete ${deletingServer?.name ?? 'server'}?`}
                description="This action cannot be undone. The selected server will be permanently removed."
                loading={singleDeleting}
                onConfirm={() => {
                    if (!deletingServer) {
                        return;
                    }

                    setSingleDeleting(true);
                    router.delete(destroy.url(deletingServer.id), {
                        onSuccess: (page) => {
                            setDeletingServer(null);
                            if (hasFailureWarning(page.props)) {
                                return;
                            }
                            toast.success(`${deletingServer.name} deleted`);
                        },
                        onFinish: () => setSingleDeleting(false),
                    });
                }}
            />
        </AppLayout>
    );
}
