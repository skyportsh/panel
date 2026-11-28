import { Head, router, useForm } from '@inertiajs/react';
import {
    Activity,
    Database,
    Ellipsis,
    Plus,
    Server,
    Trash2,
} from 'lucide-react';
import { useMemo, useRef, useState } from 'react';
import { ConfirmDeleteDialog, DataTable } from '@/components/admin/data-table';
import type { Column, PaginatedData } from '@/components/admin/data-table';
import InputError from '@/components/input-error';
import PasswordInput from '@/components/password-input';
import { Button } from '@/components/ui/button';
import {
    Dialog,
    DialogContent,
    DialogContentFull,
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
import { PlaceholderPattern } from '@/components/ui/placeholder-pattern';
import {
    Select,
    SelectContent,
    SelectItem,
    SelectTrigger,
    SelectValue,
} from '@/components/ui/select';
import { SlidingTabs } from '@/components/ui/sliding-tabs';
import type { Tab } from '@/components/ui/sliding-tabs';
import { toast } from '@/components/ui/sonner';
import { Spinner } from '@/components/ui/spinner';
import { useDialogState } from '@/hooks/use-dialog-state';
import AdminLayout from '@/layouts/admin/layout';
import AppLayout from '@/layouts/app-layout';
import { formatDate, formatRelativeTime } from '@/lib/format';
import {
    index as adminDatabases,
    bulkDestroy,
    destroy,
    store,
    test as testDatabaseHost,
    update,
} from '@/routes/admin/databases';
import type { BreadcrumbItem } from '@/types';

type NodeOption = {
    id: number;
    name: string;
};

type HostServerDatabase = {
    id: number;
    name: string;
    database: string;
    username: string;
    remote: string;
    server: { id: number; name: string } | null;
    created_at: string | null;
};

type AdminDatabaseHost = {
    id: number;
    name: string;
    host: string;
    port: number;
    username: string;
    max_databases: number | null;
    node_id: number | null;
    node: NodeOption | null;
    databases_count: number;
    databases: HostServerDatabase[];
    created_at: string;
    updated_at: string;
};

type Props = {
    databaseHosts: PaginatedData<AdminDatabaseHost>;
    nodes: NodeOption[];
    filters?: { search?: string };
};

type DatabaseHostFormData = {
    name: string;
    host: string;
    port: number;
    username: string;
    password: string;
    max_databases: number | '';
    node_id: number | '';
};

const globalNodeOption = 'all';

const breadcrumbs: BreadcrumbItem[] = [
    { title: 'Admin', href: '/admin' },
    { title: 'Databases', href: adminDatabases.url() },
];

const tabs: Tab[] = [
    { id: 'overview', label: 'Overview' },
    { id: 'edit', label: 'Edit' },
    { id: 'databases', label: 'Databases' },
    { id: 'danger', label: 'Danger' },
];

function StackedStatCard({
    label,
    value,
    description,
}: {
    label: string;
    value: string;
    description?: string;
}) {
    return (
        <div className="overflow-hidden rounded-lg bg-muted/40">
            <div className="px-4 py-2.5">
                <span className="text-xs font-medium text-muted-foreground">
                    {label}
                </span>
            </div>
            <div className="rounded-lg border border-border/70 bg-background p-5">
                <p className="text-3xl font-semibold text-foreground">
                    {value}
                </p>
                {description ? (
                    <p className="mt-1 text-xs text-muted-foreground">
                        {description}
                    </p>
                ) : null}
            </div>
        </div>
    );
}

function DatabaseHostFormFields({
    idPrefix,
    data,
    setData,
    errors,
    nodes,
    passwordRequired,
}: {
    idPrefix: string;
    data: DatabaseHostFormData;
    setData: <K extends keyof DatabaseHostFormData>(
        key: K,
        value: DatabaseHostFormData[K],
    ) => void;
    errors: Partial<Record<keyof DatabaseHostFormData, string>>;
    nodes: NodeOption[];
    passwordRequired: boolean;
}) {
    return (
        <div className="grid gap-4">
            <div className="grid gap-2">
                <Label htmlFor={`${idPrefix}-name`}>Name</Label>
                <Input
                    id={`${idPrefix}-name`}
                    value={data.name}
                    onChange={(event) => setData('name', event.target.value)}
                    placeholder="EU MariaDB Primary"
                    required
                />
                <InputError message={errors.name} />
            </div>

            <div className="grid gap-4 sm:grid-cols-3">
                <div className="grid gap-2 sm:col-span-2">
                    <Label htmlFor={`${idPrefix}-host`}>Host</Label>
                    <Input
                        id={`${idPrefix}-host`}
                        value={data.host}
                        onChange={(event) =>
                            setData('host', event.target.value)
                        }
                        placeholder="127.0.0.1"
                        required
                    />
                    <InputError message={errors.host} />
                </div>

                <div className="grid gap-2">
                    <Label htmlFor={`${idPrefix}-port`}>Port</Label>
                    <Input
                        id={`${idPrefix}-port`}
                        type="number"
                        min={1}
                        max={65535}
                        value={data.port}
                        onChange={(event) =>
                            setData('port', Number(event.target.value))
                        }
                        required
                    />
                    <InputError message={errors.port} />
                </div>
            </div>

            <div className="grid gap-4 sm:grid-cols-2">
                <div className="grid gap-2">
                    <Label htmlFor={`${idPrefix}-username`}>Username</Label>
                    <Input
                        id={`${idPrefix}-username`}
                        value={data.username}
                        onChange={(event) =>
                            setData('username', event.target.value)
                        }
                        placeholder="skyport"
                        required
                    />
                    <InputError message={errors.username} />
                </div>

                <div className="grid gap-2">
                    <Label htmlFor={`${idPrefix}-password`}>Password</Label>
                    <PasswordInput
                        id={`${idPrefix}-password`}
                        value={data.password}
                        onChange={(event) =>
                            setData('password', event.target.value)
                        }
                        placeholder={
                            passwordRequired
                                ? 'Database admin password'
                                : 'Leave empty to keep current'
                        }
                        required={passwordRequired}
                    />
                    <InputError message={errors.password} />
                </div>
            </div>

            <div className="grid gap-4 sm:grid-cols-2">
                <div className="grid gap-2">
                    <Label htmlFor={`${idPrefix}-max-databases`}>
                        Max databases
                    </Label>
                    <Input
                        id={`${idPrefix}-max-databases`}
                        type="number"
                        min={0}
                        value={data.max_databases}
                        onChange={(event) =>
                            setData(
                                'max_databases',
                                event.target.value === ''
                                    ? ''
                                    : Number(event.target.value),
                            )
                        }
                        placeholder="Unlimited"
                    />
                    <p className="text-xs text-muted-foreground">
                        Leave empty for unlimited databases.
                    </p>
                    <InputError message={errors.max_databases} />
                </div>

                <div className="grid gap-2">
                    <Label htmlFor={`${idPrefix}-node`}>Linked node</Label>
                    <Select
                        value={
                            data.node_id === ''
                                ? globalNodeOption
                                : String(data.node_id)
                        }
                        onValueChange={(value) =>
                            setData(
                                'node_id',
                                value === globalNodeOption ? '' : Number(value),
                            )
                        }
                    >
                        <SelectTrigger id={`${idPrefix}-node`}>
                            <SelectValue />
                        </SelectTrigger>
                        <SelectContent>
                            <SelectItem value={globalNodeOption}>
                                Global (All nodes)
                            </SelectItem>
                            {nodes.map((node) => (
                                <SelectItem
                                    key={node.id}
                                    value={String(node.id)}
                                >
                                    {node.name}
                                </SelectItem>
                            ))}
                        </SelectContent>
                    </Select>
                    <p className="text-xs text-muted-foreground">
                        Optional node restriction for servers using this host.
                    </p>
                    <InputError message={errors.node_id} />
                </div>
            </div>
        </div>
    );
}

function CreateDatabaseHostModal({
    open,
    nodes,
    onClose,
}: {
    open: boolean;
    nodes: NodeOption[];
    onClose: () => void;
}) {
    const form = useForm<DatabaseHostFormData>({
        name: '',
        host: '',
        port: 3306,
        username: '',
        password: '',
        max_databases: '',
        node_id: '',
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
                toast.success('Database host created');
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
        <Dialog open={open} onOpenChange={(isOpen) => !isOpen && onClose()}>
            <DialogContent className="sm:max-w-lg">
                <DialogHeader>
                    <DialogTitle>Create database host</DialogTitle>
                    <DialogDescription>
                        Configure a MySQL or MariaDB host for server database
                        provisioning.
                    </DialogDescription>
                </DialogHeader>

                <form onSubmit={submit} className="space-y-4">
                    <DatabaseHostFormFields
                        idPrefix="create-db-host"
                        data={form.data}
                        setData={form.setData}
                        errors={form.errors}
                        nodes={nodes}
                        passwordRequired
                    />

                    <div className="flex justify-end">
                        <Button
                            type="submit"
                            disabled={submitting || form.processing}
                        >
                            {(submitting || form.processing) && <Spinner />}
                            Create database host
                        </Button>
                    </div>
                </form>
            </DialogContent>
        </Dialog>
    );
}

function DatabaseHostModal({
    databaseHost,
    nodes,
    open,
    onClose,
    onDelete,
}: {
    databaseHost: AdminDatabaseHost;
    nodes: NodeOption[];
    open: boolean;
    onClose: () => void;
    onDelete: (databaseHost: AdminDatabaseHost) => void;
}) {
    const [tab, setTab] = useState('overview');
    const [testing, setTesting] = useState(false);
    const form = useForm<DatabaseHostFormData>({
        name: databaseHost.name,
        host: databaseHost.host,
        port: databaseHost.port,
        username: databaseHost.username,
        password: '',
        max_databases: databaseHost.max_databases ?? '',
        node_id: databaseHost.node_id ?? '',
    });
    const minimumMs = 500;
    const submitStart = useRef(0);
    const [submitting, setSubmitting] = useState(false);

    const submit = (event: React.FormEvent<HTMLFormElement>) => {
        event.preventDefault();
        form.patch(update.url(databaseHost.id), {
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
                form.setData('password', '');
                form.setDefaults();
                toast.success('Database host updated');
            },
            onError: (errors) => {
                Object.values(errors).forEach((message) =>
                    toast.error(message),
                );
            },
        });
    };

    const handleTestConnection = () => {
        setTesting(true);
        router.post(
            testDatabaseHost.url(databaseHost.id),
            {},
            {
                preserveScroll: true,
                onSuccess: () => {
                    toast.success('Connection to database host succeeded.');
                },
                onError: (errors) => {
                    Object.values(errors).forEach((message) =>
                        toast.error(message),
                    );
                },
                onFinish: () => setTesting(false),
            },
        );
    };

    return (
        <Dialog open={open} onOpenChange={(isOpen) => !isOpen && onClose()}>
            <DialogContentFull>
                <div className="px-8 pt-8 pb-4">
                    <div className="flex items-start justify-between gap-4">
                        <div className="min-w-0">
                            <DialogTitle className="text-lg">
                                {databaseHost.name}
                            </DialogTitle>
                            <DialogDescription className="sr-only">
                                View and manage database host{' '}
                                {databaseHost.name}.
                            </DialogDescription>
                            <p className="text-sm text-muted-foreground">
                                {databaseHost.host}:{databaseHost.port}
                            </p>
                        </div>
                        <Button
                            size="table"
                            variant="outline"
                            disabled={testing}
                            onClick={handleTestConnection}
                        >
                            {testing ? (
                                <Spinner />
                            ) : (
                                <Activity className="h-3.5 w-3.5" />
                            )}
                            Test connection
                        </Button>
                    </div>

                    <div className="mt-6">
                        <SlidingTabs
                            tabs={tabs}
                            active={tab}
                            onChange={setTab}
                        />
                    </div>
                </div>

                <div className="border-t border-border/60" />

                <div className="min-h-0 flex-1 overflow-x-hidden overflow-y-auto px-6 py-6">
                    {tab === 'overview' ? (
                        <div className="flex gap-6">
                            <div className="min-w-0 flex-1 space-y-1">
                                {[
                                    {
                                        label: 'Host ID',
                                        value: `#${databaseHost.id}`,
                                    },
                                    {
                                        label: 'Name',
                                        value: databaseHost.name,
                                    },
                                    {
                                        label: 'Endpoint',
                                        value: `${databaseHost.host}:${databaseHost.port}`,
                                    },
                                    {
                                        label: 'Username',
                                        value: databaseHost.username,
                                    },
                                    {
                                        label: 'Linked node',
                                        value:
                                            databaseHost.node?.name ??
                                            'Global (All nodes)',
                                    },
                                    {
                                        label: 'Max databases',
                                        value:
                                            databaseHost.max_databases === null
                                                ? 'Unlimited'
                                                : String(
                                                      databaseHost.max_databases,
                                                  ),
                                    },
                                    {
                                        label: 'Created',
                                        value: formatDate(
                                            databaseHost.created_at,
                                            true,
                                        ),
                                    },
                                    {
                                        label: 'Last updated',
                                        value: formatDate(
                                            databaseHost.updated_at,
                                            true,
                                        ),
                                    },
                                ].map((item) => (
                                    <div
                                        key={item.label}
                                        className="flex items-center justify-between rounded-md px-3 py-2.5"
                                    >
                                        <span className="text-sm text-muted-foreground">
                                            {item.label}
                                        </span>
                                        <span className="text-sm font-medium text-foreground">
                                            {item.value}
                                        </span>
                                    </div>
                                ))}
                            </div>

                            <div className="w-75 shrink-0 space-y-3">
                                <StackedStatCard
                                    label="Databases"
                                    value={String(databaseHost.databases_count)}
                                    description={
                                        databaseHost.max_databases === null
                                            ? 'Unlimited capacity'
                                            : `Of ${databaseHost.max_databases} maximum databases`
                                    }
                                />
                            </div>
                        </div>
                    ) : null}

                    {tab === 'edit' ? (
                        <div className="max-w-xl">
                            <h3 className="text-sm font-semibold text-foreground">
                                Host configuration
                            </h3>
                            <p className="mt-1 text-xs text-muted-foreground">
                                Update connection details, credentials, and
                                capacity limits.
                            </p>

                            <form onSubmit={submit} className="mt-6 space-y-4">
                                <DatabaseHostFormFields
                                    idPrefix="edit-db-host"
                                    data={form.data}
                                    setData={form.setData}
                                    errors={form.errors}
                                    nodes={nodes}
                                    passwordRequired={false}
                                />

                                <div className="flex justify-end">
                                    <Button
                                        type="submit"
                                        disabled={submitting || form.processing}
                                    >
                                        {(submitting || form.processing) && (
                                            <Spinner />
                                        )}
                                        Save changes
                                    </Button>
                                </div>
                            </form>
                        </div>
                    ) : null}

                    {tab === 'databases' ? (
                        <div className="space-y-4">
                            <div>
                                <h3 className="text-sm font-semibold text-foreground">
                                    Provisioned server databases
                                </h3>
                                <p className="mt-1 text-xs text-muted-foreground">
                                    Active databases currently hosted on{' '}
                                    {databaseHost.name}.
                                </p>
                            </div>

                            {databaseHost.databases.length > 0 ? (
                                <div className="grid gap-2 sm:grid-cols-2">
                                    {databaseHost.databases.map((db) => (
                                        <div
                                            key={db.id}
                                            className="flex items-center gap-3 rounded-xl border border-border/70 bg-muted/20 px-1 py-1"
                                        >
                                            <div className="relative flex h-14 w-14 shrink-0 items-center justify-center overflow-hidden rounded-lg bg-background text-muted-foreground shadow-xs ring-1 ring-border/60">
                                                <PlaceholderPattern
                                                    patternSize={4}
                                                    className="pointer-events-none absolute inset-0 size-full stroke-current opacity-[0.12]"
                                                />
                                                <Database className="relative h-4 w-4" />
                                            </div>
                                            <div className="min-w-0 flex-1 pr-3 pl-2">
                                                <div className="flex items-center gap-2">
                                                    <code className="truncate text-sm font-medium text-foreground">
                                                        {db.database}
                                                    </code>
                                                    <span className="inline-flex shrink-0 items-center rounded-full bg-muted px-2 py-0.5 text-[11px] font-medium text-muted-foreground">
                                                        {db.remote}
                                                    </span>
                                                </div>
                                                <p className="mt-0.5 flex items-center gap-1.5 truncate text-xs text-muted-foreground">
                                                    <span>{db.username}</span>
                                                    {db.server ? (
                                                        <>
                                                            <span>·</span>
                                                            <span className="inline-flex items-center gap-1">
                                                                <Server className="h-3 w-3" />
                                                                {db.server.name}
                                                            </span>
                                                        </>
                                                    ) : null}
                                                </p>
                                            </div>
                                        </div>
                                    ))}
                                </div>
                            ) : (
                                <div className="rounded-xl border border-dashed border-sidebar-border/70 px-4 py-6 text-center dark:border-sidebar-border">
                                    <p className="text-xs text-muted-foreground">
                                        No server databases exist on this host
                                        yet.
                                    </p>
                                </div>
                            )}
                        </div>
                    ) : null}

                    {tab === 'danger' ? (
                        <div className="max-w-xl space-y-4">
                            <div className="overflow-hidden rounded-lg bg-muted/40">
                                <div className="px-4 py-2.5">
                                    <span className="text-xs font-medium text-muted-foreground">
                                        Danger zone
                                    </span>
                                </div>
                                <div className="rounded-lg border border-border/70 bg-background p-5">
                                    <div className="flex items-center justify-between gap-4">
                                        <div>
                                            <h3 className="text-sm font-semibold text-foreground">
                                                Delete database host
                                            </h3>
                                            <p className="mt-1 text-sm text-muted-foreground">
                                                {databaseHost.databases_count >
                                                0
                                                    ? 'Delete all server databases on this host before removing it.'
                                                    : 'Permanently remove this database host from the panel.'}
                                            </p>
                                        </div>
                                        <Button
                                            variant="destructive"
                                            className="cursor-pointer"
                                            disabled={
                                                databaseHost.databases_count > 0
                                            }
                                            onClick={() =>
                                                onDelete(databaseHost)
                                            }
                                        >
                                            <Trash2 className="h-4 w-4" />
                                            Delete
                                        </Button>
                                    </div>
                                </div>
                            </div>
                        </div>
                    ) : null}
                </div>
            </DialogContentFull>
        </Dialog>
    );
}

export default function AdminDatabases({
    databaseHosts,
    nodes,
    filters,
}: Props) {
    const [search, setSearch] = useState(filters?.search ?? '');
    const viewingHostDialog = useDialogState<AdminDatabaseHost>();
    const creatingHostDialog = useDialogState<boolean>();
    const [deletingHost, setDeletingHost] = useState<AdminDatabaseHost | null>(
        null,
    );
    const [singleDeleting, setSingleDeleting] = useState(false);

    const navigate = (params: Record<string, string | undefined>) => {
        router.get(adminDatabases.url(), params as Record<string, string>, {
            preserveState: true,
            replace: true,
        });
    };

    const handleSearch = (value: string) => {
        setSearch(value);
        navigate({ search: value || undefined });
    };

    const hostMap = useMemo(
        () => new Map(databaseHosts.data.map((host) => [host.id, host])),
        [databaseHosts.data],
    );

    const columns: Column<AdminDatabaseHost>[] = [
        {
            label: 'Host',
            width: 'w-[34%]',
            render: (host) => (
                <div className="min-w-0">
                    <p className="truncate text-sm font-medium text-foreground">
                        {host.name}
                    </p>
                    <p className="truncate font-mono text-xs text-muted-foreground">
                        {host.host}:{host.port}
                    </p>
                </div>
            ),
        },
        {
            label: 'Node / User',
            width: 'w-[28%]',
            render: (host) => (
                <div className="min-w-0 text-xs text-muted-foreground">
                    <p className="truncate text-sm text-foreground">
                        {host.node?.name ?? 'Global'}
                    </p>
                    <p className="truncate">{host.username}</p>
                </div>
            ),
        },
        {
            label: 'Databases',
            width: 'w-[18%]',
            render: (host) => (
                <div className="text-sm font-medium text-foreground">
                    {host.databases_count}
                    {host.max_databases !== null
                        ? ` / ${host.max_databases}`
                        : ''}
                </div>
            ),
        },
        {
            label: 'Last updated',
            width: 'flex-1',
            render: (host) => (
                <span className="text-xs text-muted-foreground">
                    {formatRelativeTime(host.updated_at)}
                </span>
            ),
        },
    ];

    const rowMenu = (host: AdminDatabaseHost) => (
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
                    onSelect={() => setDeletingHost(host)}
                >
                    <Trash2 className="mr-2 h-4 w-4" />
                    Delete
                </DropdownMenuItem>
            </DropdownMenuContent>
        </DropdownMenu>
    );

    const activeViewingHost = viewingHostDialog.payload
        ? (hostMap.get(viewingHostDialog.payload.id) ??
          viewingHostDialog.payload)
        : null;

    return (
        <AppLayout breadcrumbs={breadcrumbs}>
            <Head title="Admin — Databases" />

            <AdminLayout
                title="Databases"
                description="Manage database hosts available for server databases."
            >
                <DataTable
                    data={databaseHosts}
                    columns={columns}
                    searchValue={search}
                    onSearch={handleSearch}
                    onRowClick={(host) =>
                        viewingHostDialog.show(hostMap.get(host.id) ?? host)
                    }
                    rowMenu={rowMenu}
                    bulkDeleteUrl={bulkDestroy.url()}
                    entityName="database host"
                    emptyMessage="No database hosts found"
                    actions={
                        <Button
                            size="table"
                            onClick={() => creatingHostDialog.show(true)}
                        >
                            <Plus className="h-3.5 w-3.5" />
                            Create new
                        </Button>
                    }
                />
            </AdminLayout>

            {creatingHostDialog.payload ? (
                <CreateDatabaseHostModal
                    open={creatingHostDialog.open}
                    nodes={nodes}
                    onClose={creatingHostDialog.hide}
                />
            ) : null}

            {activeViewingHost ? (
                <DatabaseHostModal
                    key={activeViewingHost.id}
                    databaseHost={activeViewingHost}
                    nodes={nodes}
                    open={viewingHostDialog.open}
                    onClose={viewingHostDialog.hide}
                    onDelete={setDeletingHost}
                />
            ) : null}

            <ConfirmDeleteDialog
                open={deletingHost !== null}
                onOpenChange={(open) => {
                    if (!open) {
                        setDeletingHost(null);
                    }
                }}
                title={`Delete ${deletingHost?.name ?? 'database host'}?`}
                description="This action cannot be undone. The selected database host will be permanently removed."
                loading={singleDeleting}
                onConfirm={() => {
                    if (!deletingHost) {
                        return;
                    }

                    setSingleDeleting(true);
                    router.delete(destroy.url(deletingHost.id), {
                        onSuccess: () => {
                            toast.success(`${deletingHost.name} deleted`);
                            if (
                                viewingHostDialog.payload?.id ===
                                deletingHost.id
                            ) {
                                viewingHostDialog.hide();
                            }
                            setDeletingHost(null);
                        },
                        onError: (errors) => {
                            Object.values(errors).forEach((message) =>
                                toast.error(message),
                            );
                        },
                        onFinish: () => setSingleDeleting(false),
                    });
                }}
            />
        </AppLayout>
    );
}
