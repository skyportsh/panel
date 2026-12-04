import { Head, router, useForm } from '@inertiajs/react';
import { Ellipsis, Plus, ShieldCheck, ShieldX, Trash2 } from 'lucide-react';
import { useEffect, useRef, useState } from 'react';
import {
    bulkDestroy,
    destroy,
    index as adminNodes,
    show,
    store,
} from '@/routes/admin/nodes';
import { ConfirmDeleteDialog, DataTable } from '@/components/admin/data-table';
import {
    NodeConnectionIndicator,
    NodeFormFields,
} from '@/components/admin/node-parts';
import type {
    AdminNode,
    LocationOption,
    NodeFormData,
} from '@/components/admin/node-parts';
import type { Column, PaginatedData } from '@/components/admin/data-table';
import { CountryFlagIcon } from '@/components/country-flag';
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
import {
    Tooltip,
    TooltipContent,
    TooltipTrigger,
} from '@/components/ui/tooltip';
import { useDialogState } from '@/hooks/use-dialog-state';
import AdminLayout from '@/layouts/admin/layout';
import AppLayout from '@/layouts/app-layout';
import type { BreadcrumbItem } from '@/types';

type Props = {
    nodes: PaginatedData<AdminNode>;
    locations?: LocationOption[];
    filters?: { search?: string };
};

const breadcrumbs: BreadcrumbItem[] = [
    { title: 'Admin', href: '/admin' },
    { title: 'Nodes', href: adminNodes.url() },
];

function CreateNodeModal({
    open,
    onClose,
    locations,
}: {
    open: boolean;
    onClose: () => void;
    locations: LocationOption[];
}) {
    const form = useForm<NodeFormData>({
        name: '',
        location_id: locations[0]?.id ?? '',
        fqdn: '',
        daemon_port: 2800,
        sftp_port: 3128,
        use_ssl: false,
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
                toast.success('Node created');
                onClose();
            },
            onError: (errors: Record<string, string>) => {
                Object.values(errors).forEach((message) => {
                    toast.error(message);
                });
            },
        });
    };

    return (
        <Dialog open={open} onOpenChange={(open) => !open && onClose()}>
            <DialogContent className="sm:max-w-lg">
                <DialogHeader>
                    <DialogTitle>Create node</DialogTitle>
                    <DialogDescription className="sr-only">
                        Create a new node and assign it to an existing location.
                    </DialogDescription>
                </DialogHeader>

                <form onSubmit={submit} className="space-y-4">
                    <NodeFormFields
                        data={form.data}
                        setData={form.setData}
                        errors={form.errors}
                        locations={locations}
                    />

                    <div className="flex justify-end">
                        <Button
                            type="submit"
                            disabled={submitting || form.processing}
                        >
                            {(submitting || form.processing) && <Spinner />}
                            Create node
                        </Button>
                    </div>
                </form>
            </DialogContent>
        </Dialog>
    );
}

export default function Nodes({ nodes, locations = [], filters }: Props) {
    const hasLocations = locations.length > 0;
    const [search, setSearch] = useState(filters?.search ?? '');
    const creatingNodeDialog = useDialogState<boolean>();
    const [deletingNode, setDeletingNode] = useState<AdminNode | null>(null);
    const [singleDeleting, setSingleDeleting] = useState(false);
    const [now, setNow] = useState(() => Date.now());

    const navigate = (params: Record<string, string | undefined>) => {
        router.get(adminNodes.url(), params as Record<string, string>, {
            preserveState: true,
            replace: true,
        });
    };

    const handleSearch = (value: string) => {
        setSearch(value);
        navigate({ search: value || undefined });
    };

    useEffect(() => {
        const timer = window.setInterval(() => {
            setNow(Date.now());
        }, 1000);

        return () => window.clearInterval(timer);
    }, []);

    useEffect(() => {
        router.reload({ only: ['locations'] });

        const poller = window.setInterval(() => {
            router.get(
                window.location.pathname + window.location.search,
                {},
                {
                    only: ['nodes', 'locations'],
                    preserveScroll: true,
                    preserveState: true,
                    replace: true,
                },
            );
        }, 5000);

        return () => window.clearInterval(poller);
    }, []);

    const columns: Column<AdminNode>[] = [
        {
            label: 'Node',
            width: 'w-[34%]',
            render: (node) => (
                <div className="flex min-w-0 items-center gap-3">
                    <div className="flex size-9 shrink-0 items-center justify-center rounded-md">
                        <NodeConnectionIndicator node={node} now={now} />
                    </div>
                    <div className="min-w-0">
                        <p className="truncate text-sm font-medium text-foreground">
                            {node.name}
                        </p>
                        <p className="truncate text-xs text-muted-foreground">
                            {node.fqdn}
                        </p>
                    </div>
                </div>
            ),
        },
        {
            label: 'Location',
            width: 'w-[20%]',
            render: (node) => (
                <div className="flex items-center gap-2">
                    <CountryFlagIcon
                        countryName={node.location.country}
                        className="size-4"
                    />
                    <div className="min-w-0">
                        <p className="truncate text-sm font-medium text-foreground">
                            {node.location.name}
                        </p>
                        <p className="truncate text-xs text-muted-foreground">
                            {node.location.country}
                        </p>
                    </div>
                </div>
            ),
        },
        {
            label: 'SSL',
            width: 'w-[8%]',
            render: (node) => (
                <div className="flex items-center">
                    {node.use_ssl ? (
                        <Tooltip>
                            <TooltipTrigger asChild>
                                <ShieldCheck className="h-4 w-4 text-emerald-500" />
                            </TooltipTrigger>
                            <TooltipContent>SSL enabled</TooltipContent>
                        </Tooltip>
                    ) : (
                        <Tooltip>
                            <TooltipTrigger asChild>
                                <ShieldX className="h-4 w-4 text-muted-foreground/60" />
                            </TooltipTrigger>
                            <TooltipContent>SSL disabled</TooltipContent>
                        </Tooltip>
                    )}
                </div>
            ),
        },
    ];

    const rowMenu = (node: AdminNode) => (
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
                    onSelect={() => setDeletingNode(node)}
                >
                    <Trash2 className="mr-2 h-4 w-4" />
                    Delete
                </DropdownMenuItem>
            </DropdownMenuContent>
        </DropdownMenu>
    );

    return (
        <AppLayout breadcrumbs={breadcrumbs}>
            <Head title="Admin — Nodes" />

            <AdminLayout
                title="Nodes"
                description="Nodes are where your servers live."
            >
                <DataTable
                    data={nodes}
                    columns={columns}
                    searchValue={search}
                    onSearch={handleSearch}
                    onRowClick={(node) => router.visit(show.url(node.id))}
                    rowMenu={rowMenu}
                    bulkDeleteUrl={bulkDestroy.url()}
                    entityName="node"
                    emptyMessage="No nodes found"
                    actions={
                        <Tooltip>
                            <TooltipTrigger asChild>
                                <span>
                                    <Button
                                        size="table"
                                        onClick={() =>
                                            creatingNodeDialog.show(true)
                                        }
                                        disabled={!hasLocations}
                                    >
                                        <Plus className="h-3.5 w-3.5" />
                                        Create new
                                    </Button>
                                </span>
                            </TooltipTrigger>
                            {!hasLocations ? (
                                <TooltipContent side="top">
                                    Create a location before adding a node.
                                </TooltipContent>
                            ) : null}
                        </Tooltip>
                    }
                />
            </AdminLayout>

            {creatingNodeDialog.payload ? (
                <CreateNodeModal
                    open={creatingNodeDialog.open}
                    onClose={creatingNodeDialog.hide}
                    locations={locations}
                />
            ) : null}

            <ConfirmDeleteDialog
                open={deletingNode !== null}
                onOpenChange={(open) => {
                    if (!open) {
                        setDeletingNode(null);
                    }
                }}
                title={`Delete ${deletingNode?.name ?? 'node'}?`}
                description="This action cannot be undone. The selected node will be permanently removed."
                loading={singleDeleting}
                onConfirm={() => {
                    if (!deletingNode) {
                        return;
                    }

                    setSingleDeleting(true);
                    router.delete(destroy.url(deletingNode.id), {
                        onSuccess: () => {
                            toast.success(`${deletingNode.name} deleted`);
                            setDeletingNode(null);
                        },
                        onFinish: () => setSingleDeleting(false),
                    });
                }}
            />
        </AppLayout>
    );
}
