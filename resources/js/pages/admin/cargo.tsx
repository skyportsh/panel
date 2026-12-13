import { Head, Link, router, useForm } from '@inertiajs/react';
import {
    Ellipsis,
    FileUp,
    Plus,
    Trash2,
    Upload,
    Warehouse,
} from 'lucide-react';
import { useRef, useState } from 'react';
import {
    bulkDestroy,
    destroy,
    index as adminCargo,
    show,
    importMethod as importCargo,
    store,
} from '@/routes/admin/cargo';
import { index as depotIndex } from '@/routes/admin/depot';
import { sourceLabel } from '@/components/admin/cargo-parts';
import type { AdminCargo } from '@/components/admin/cargo-parts';
import { ConfirmDeleteDialog, DataTable } from '@/components/admin/data-table';
import type { Column, PaginatedData } from '@/components/admin/data-table';
import InputError from '@/components/input-error';
import { Button, buttonVariants } from '@/components/ui/button';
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
import { Input } from '@/components/ui/input';
import { Label } from '@/components/ui/label';
import { toast } from '@/components/ui/sonner';
import { Spinner } from '@/components/ui/spinner';
import { useDialogState } from '@/hooks/use-dialog-state';
import AdminLayout from '@/layouts/admin/layout';
import AppLayout from '@/layouts/app-layout';
import { cn } from '@/lib/utils';
import type { BreadcrumbItem } from '@/types';

type Props = {
    cargo: PaginatedData<AdminCargo>;
    filters: { search: string };
    depot_updates: number;
    bays: { id: number; name: string }[];
};

type CreateCargoFormData = {
    name: string;
    author: string;
    description: string;
    startup: string;
};

type ImportCargoFormData = {
    content: string;
};

const breadcrumbs: BreadcrumbItem[] = [
    { title: 'Admin', href: '/admin' },
    { title: 'Cargo', href: adminCargo.url() },
];

function CreateCargoModal({
    open,
    onClose,
}: {
    open: boolean;
    onClose: () => void;
}) {
    const form = useForm<CreateCargoFormData>({
        name: '',
        author: '',
        description: '',
        startup: './start.sh',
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
                toast.success('Cargo created');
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
        <Dialog open={open} onOpenChange={(open) => !open && onClose()}>
            <DialogContent className="sm:max-w-lg">
                <DialogHeader>
                    <DialogTitle>Create cargo</DialogTitle>
                    <DialogDescription>
                        Start a new reusable server recipe with a clean
                        .cargofile scaffold.
                    </DialogDescription>
                </DialogHeader>

                <form onSubmit={submit} className="space-y-4">
                    <div className="grid gap-2">
                        <Label htmlFor="cargo-name">Name</Label>
                        <Input
                            id="cargo-name"
                            value={form.data.name}
                            onChange={(event) =>
                                form.setData('name', event.target.value)
                            }
                            placeholder="Paper"
                            required
                        />
                        <InputError message={form.errors.name} />
                    </div>

                    <div className="grid gap-2">
                        <Label htmlFor="cargo-author">Author</Label>
                        <Input
                            id="cargo-author"
                            value={form.data.author}
                            onChange={(event) =>
                                form.setData('author', event.target.value)
                            }
                            placeholder="hello@skyport.dev"
                            required
                        />
                        <InputError message={form.errors.author} />
                    </div>

                    <div className="grid gap-2">
                        <Label htmlFor="cargo-description">Description</Label>
                        <textarea
                            id="cargo-description"
                            value={form.data.description}
                            onChange={(event) =>
                                form.setData('description', event.target.value)
                            }
                            placeholder="Describe what this cargo runs and how operators should use it."
                            className="min-h-24 w-full rounded-lg border border-input bg-background px-3 py-2 text-sm text-foreground shadow-xs outline-none transition-[color,box-shadow] focus-visible:border-ring focus-visible:ring-ring/50 focus-visible:ring-[3px]"
                        />
                        <InputError message={form.errors.description} />
                    </div>

                    <div className="grid gap-2">
                        <Label htmlFor="cargo-startup">Startup command</Label>
                        <Input
                            id="cargo-startup"
                            value={form.data.startup}
                            onChange={(event) =>
                                form.setData('startup', event.target.value)
                            }
                            placeholder="./start.sh"
                            required
                        />
                        <InputError message={form.errors.startup} />
                    </div>

                    <div className="flex justify-end">
                        <Button
                            type="submit"
                            disabled={submitting || form.processing}
                        >
                            {(submitting || form.processing) && <Spinner />}
                            Create cargo
                        </Button>
                    </div>
                </form>
            </DialogContent>
        </Dialog>
    );
}

function ImportCargoModal({
    open,
    onClose,
}: {
    open: boolean;
    onClose: () => void;
}) {
    const form = useForm<ImportCargoFormData>({
        content: '',
    });
    const minimumMs = 500;
    const submitStart = useRef(0);
    const fileInputRef = useRef<HTMLInputElement | null>(null);
    const [submitting, setSubmitting] = useState(false);
    const [selectedFileName, setSelectedFileName] = useState('');

    const handleFileChange = async (
        event: React.ChangeEvent<HTMLInputElement>,
    ) => {
        const file = event.target.files?.[0];

        if (!file) {
            setSelectedFileName('');
            form.setData('content', '');
            return;
        }

        setSelectedFileName(file.name);
        form.clearErrors('content');
        form.setData('content', await file.text());
    };

    const submit = (event: React.FormEvent<HTMLFormElement>) => {
        event.preventDefault();

        if (!form.data.content) {
            form.setError('content', 'Please choose a cargo file to import.');
            return;
        }

        form.post(importCargo.url(), {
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
                toast.success('Cargo imported');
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
        <Dialog open={open} onOpenChange={(open) => !open && onClose()}>
            <DialogContent className="sm:max-w-3xl">
                <DialogHeader>
                    <DialogTitle>Import cargo</DialogTitle>
                    <DialogDescription>
                        Select a Skyport .cargofile or a Pterodactyl egg export.
                        Skyport will auto-detect the format and normalize it.
                    </DialogDescription>
                </DialogHeader>

                <form onSubmit={submit} className="space-y-4">
                    <div className="rounded-lg border border-border/70 bg-muted/30 px-4 py-3 text-sm text-muted-foreground">
                        <p className="font-medium text-foreground">
                            Supported formats
                        </p>
                        <p className="mt-1">
                            • Skyport .cargofile JSON ({'{'} meta.version:
                            &nbsp;SPDL_v1 {'}'})
                        </p>
                        <p>
                            • Pterodactyl egg JSON ({'{'} meta.version:
                            &nbsp;PTDL_v1/PTDL_v2 {'}'})
                        </p>
                    </div>

                    <div className="grid gap-2">
                        <Label htmlFor="cargo-import-file">Cargo file</Label>
                        <input
                            ref={fileInputRef}
                            id="cargo-import-file"
                            type="file"
                            accept=".cargofile,.json,application/json"
                            className="hidden"
                            onChange={handleFileChange}
                        />
                        <div className="rounded-lg border border-dashed border-border/70 bg-background p-4">
                            <div className="flex flex-col gap-3 sm:flex-row sm:items-center sm:justify-between">
                                <div className="min-w-0">
                                    <p className="text-sm font-medium text-foreground">
                                        {selectedFileName || 'No file selected'}
                                    </p>
                                    <p className="mt-1 text-xs text-muted-foreground">
                                        Choose a .cargofile or egg export from
                                        your computer.
                                    </p>
                                </div>
                                <Button
                                    type="button"
                                    variant="outline"
                                    className="cursor-pointer"
                                    onClick={() =>
                                        fileInputRef.current?.click()
                                    }
                                >
                                    <Upload className="h-4 w-4" />
                                    Select file
                                </Button>
                            </div>
                        </div>
                        <InputError message={form.errors.content} />
                    </div>

                    <div className="flex justify-end">
                        <Button
                            type="submit"
                            disabled={submitting || form.processing}
                        >
                            {(submitting || form.processing) && <Spinner />}
                            Import cargo
                        </Button>
                    </div>
                </form>
            </DialogContent>
        </Dialog>
    );
}

export default function Cargo({
    cargo,
    filters,
    depot_updates: depotUpdates,
    bays,
}: Props) {
    const bayNames = new Map(bays.map((bay) => [bay.id, bay.name]));
    const [search, setSearch] = useState(filters.search);
    const creatingCargoDialog = useDialogState<boolean>();
    const importingCargoDialog = useDialogState<boolean>();
    const [deletingCargo, setDeletingCargo] = useState<AdminCargo | null>(null);
    const [singleDeleting, setSingleDeleting] = useState(false);

    const navigate = (params: Record<string, string | undefined>) => {
        router.get(adminCargo.url(), params as Record<string, string>, {
            preserveState: true,
            replace: true,
        });
    };

    const handleSearch = (value: string) => {
        setSearch(value);
        navigate({ search: value || undefined });
    };

    const columns: Column<AdminCargo>[] = [
        {
            label: 'Cargo',
            width: 'min-w-0 flex-1 pr-3 sm:w-[34%] sm:flex-none sm:shrink-0 sm:pr-4',
            render: (item) => (
                <div className="min-w-0">
                    <p className="truncate text-sm font-medium text-foreground">
                        {item.name}
                    </p>
                    <p className="truncate text-xs text-muted-foreground">
                        {item.author}
                    </p>
                    <div className="mt-1 flex flex-wrap items-center gap-1.5 sm:hidden">
                        <span
                            className={cn(
                                'inline-flex shrink-0 whitespace-nowrap rounded-full px-2 py-0.5 text-[11px] font-medium',
                                item.source_type === 'pterodactyl'
                                    ? 'bg-sky-500/10 text-sky-600 dark:text-sky-400'
                                    : 'bg-brand/12 text-brand dark:text-[#ff8a6b]',
                            )}
                        >
                            {sourceLabel(item.source_type)}
                        </span>
                        {item.cargo_bay_id !== null &&
                        bayNames.has(item.cargo_bay_id) ? (
                            <span className="truncate text-[11px] text-muted-foreground">
                                {bayNames.get(item.cargo_bay_id)}
                            </span>
                        ) : null}
                    </div>
                </div>
            ),
        },
        {
            label: 'Source',
            width: 'hidden sm:flex sm:w-[20%] sm:min-w-[7.5rem] sm:shrink-0 sm:items-center sm:pr-4',
            render: (item) => (
                <span
                    className={cn(
                        'inline-flex shrink-0 whitespace-nowrap rounded-full px-2.5 py-0.5 text-xs font-medium',
                        item.source_type === 'pterodactyl'
                            ? 'bg-sky-500/10 text-sky-600 dark:text-sky-400'
                            : 'bg-brand/12 text-brand dark:text-[#ff8a6b]',
                    )}
                >
                    {sourceLabel(item.source_type)}
                </span>
            ),
        },
        {
            label: 'Bay',
            width: 'hidden md:block md:w-[18%] md:min-w-0 md:shrink-0 md:pr-4',
            render: (item) =>
                item.cargo_bay_id !== null &&
                bayNames.has(item.cargo_bay_id) ? (
                    <span className="block truncate text-sm text-foreground">
                        {bayNames.get(item.cargo_bay_id)}
                    </span>
                ) : (
                    <span className="block truncate text-xs text-muted-foreground">
                        Not in a bay
                    </span>
                ),
        },
        {
            label: 'Contents',
            width: 'shrink-0 pr-2 text-right sm:w-[14%] sm:min-w-[4.5rem] sm:pr-0 sm:text-left',
            render: (item) => (
                <div className="whitespace-nowrap text-xs text-muted-foreground">
                    <p>{item.variables_count} vars</p>
                    <p>{item.docker_images_count} images</p>
                </div>
            ),
        },
    ];

    const rowMenu = (item: AdminCargo) => (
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
                    onSelect={() => setDeletingCargo(item)}
                >
                    <Trash2 className="mr-2 h-4 w-4" />
                    Delete
                </DropdownMenuItem>
            </DropdownMenuContent>
        </DropdownMenu>
    );

    return (
        <AppLayout breadcrumbs={breadcrumbs}>
            <Head title="Admin — Cargo" />

            <AdminLayout
                title="Cargo"
                description="Server recipes that contain Docker images, variables, and so on."
            >
                <DataTable
                    data={cargo}
                    columns={columns}
                    searchValue={search}
                    onSearch={handleSearch}
                    onRowClick={(item) => router.visit(show.url(item.id))}
                    rowMenu={rowMenu}
                    bulkDeleteUrl={bulkDestroy.url()}
                    entityName="cargo"
                    emptyMessage="No cargo found"
                    actions={
                        <>
                            <Link
                                href={depotIndex.url()}
                                className={buttonVariants({
                                    size: 'table',
                                    variant: 'outline',
                                })}
                            >
                                <Warehouse className="h-3.5 w-3.5" />
                                Depot
                                {depotUpdates > 0 ? (
                                    <span className="rounded-full bg-amber-500/15 px-1.5 text-[10px] font-semibold text-amber-600 dark:text-amber-400">
                                        {depotUpdates}
                                    </span>
                                ) : null}
                            </Link>
                            <Button
                                size="table"
                                variant="outline"
                                onClick={() => importingCargoDialog.show(true)}
                            >
                                <FileUp className="h-3.5 w-3.5" />
                                Import
                            </Button>
                            <Button
                                size="table"
                                onClick={() => creatingCargoDialog.show(true)}
                            >
                                <Plus className="h-3.5 w-3.5" />
                                Create new
                            </Button>
                        </>
                    }
                />
            </AdminLayout>

            {creatingCargoDialog.payload ? (
                <CreateCargoModal
                    open={creatingCargoDialog.open}
                    onClose={creatingCargoDialog.hide}
                />
            ) : null}

            {importingCargoDialog.payload ? (
                <ImportCargoModal
                    open={importingCargoDialog.open}
                    onClose={importingCargoDialog.hide}
                />
            ) : null}

            <ConfirmDeleteDialog
                open={deletingCargo !== null}
                onOpenChange={(open) => {
                    if (!open) {
                        setDeletingCargo(null);
                    }
                }}
                title={`Delete ${deletingCargo?.name ?? 'cargo'}?`}
                description="This action cannot be undone. The selected cargo will be permanently removed."
                loading={singleDeleting}
                onConfirm={() => {
                    if (!deletingCargo) {
                        return;
                    }

                    setSingleDeleting(true);
                    router.delete(destroy.url(deletingCargo.id), {
                        onSuccess: () => {
                            toast.success(`${deletingCargo.name} deleted`);
                            setDeletingCargo(null);
                        },
                        onFinish: () => setSingleDeleting(false),
                    });
                }}
            />
        </AppLayout>
    );
}
