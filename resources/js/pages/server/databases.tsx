import { Head, router, useForm, usePage } from '@inertiajs/react';
import {
    Copy,
    Database,
    Eye,
    EyeOff,
    Plus,
    RefreshCw,
    Trash2,
} from 'lucide-react';
import { useState } from 'react';
import {
    destroy,
    rotatePassword,
    store,
} from '@/actions/App/Http/Controllers/Client/ServerDatabasesController';
import Heading from '@/components/heading';
import InputError from '@/components/input-error';
import {
    AlertDialog,
    AlertDialogAction,
    AlertDialogCancel,
    AlertDialogContent,
    AlertDialogDescription,
    AlertDialogFooter,
    AlertDialogHeader,
    AlertDialogTitle,
    AlertDialogTrigger,
} from '@/components/ui/alert-dialog';
import { Button } from '@/components/ui/button';
import {
    Dialog,
    DialogContent,
    DialogDescription,
    DialogFooter,
    DialogHeader,
    DialogTitle,
    DialogTrigger,
} from '@/components/ui/dialog';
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
import { toast } from '@/components/ui/sonner';
import { Spinner } from '@/components/ui/spinner';
import {
    Tooltip,
    TooltipContent,
    TooltipTrigger,
} from '@/components/ui/tooltip';
import AppLayout from '@/layouts/app-layout';
import { hasServerPermission } from '@/lib/server-permissions';
import { home } from '@/routes';
import { console as serverConsole } from '@/routes/client/servers';
import type { BreadcrumbItem } from '@/types';

type DatabaseHostEntry = {
    id: number;
    name: string;
    host: string;
    port: number;
    max_databases: number | null;
    databases_count: number;
    has_capacity: boolean;
};

type ServerDatabaseEntry = {
    id: number;
    name: string;
    database: string;
    username: string;
    remote: string;
    password: string | null;
    host: {
        id: number;
        name: string;
        host: string;
        port: number;
    } | null;
    created_at: string | null;
};

type Props = {
    server: {
        id: number;
        name: string;
        status: string;
        node_id: number;
        database_limit: number;
    };
    databases: ServerDatabaseEntry[];
    hosts: DatabaseHostEntry[];
    canViewPassword: boolean;
};

function copyToClipboard(text: string) {
    void navigator.clipboard.writeText(text).then(() => {
        toast.success('Copied to clipboard.');
    });
}

function DetailRow({
    label,
    value,
    secret = false,
}: {
    label: string;
    value: string;
    secret?: boolean;
}) {
    const [revealed, setRevealed] = useState(false);
    const displayValue = secret && !revealed ? '•'.repeat(16) : value;

    return (
        <div className="flex items-center justify-between gap-3 rounded-md bg-muted/20 px-4 py-3">
            <div className="min-w-0 flex-1">
                <p className="text-xs text-muted-foreground">{label}</p>
                <code className="block truncate text-sm font-medium text-foreground">
                    {displayValue}
                </code>
            </div>
            <div className="flex shrink-0 items-center gap-1">
                {secret ? (
                    <Tooltip>
                        <TooltipTrigger asChild>
                            <Button
                                type="button"
                                variant="ghost"
                                size="icon"
                                className="h-8 w-8 text-muted-foreground"
                                onClick={() => setRevealed((prev) => !prev)}
                                aria-label={
                                    revealed ? 'Hide password' : 'Show password'
                                }
                            >
                                {revealed ? (
                                    <EyeOff className="h-3.5 w-3.5" />
                                ) : (
                                    <Eye className="h-3.5 w-3.5" />
                                )}
                            </Button>
                        </TooltipTrigger>
                        <TooltipContent>
                            {revealed ? 'Hide password' : 'Show password'}
                        </TooltipContent>
                    </Tooltip>
                ) : null}
                <Tooltip>
                    <TooltipTrigger asChild>
                        <Button
                            type="button"
                            variant="ghost"
                            size="icon"
                            className="h-8 w-8 text-muted-foreground"
                            onClick={() => copyToClipboard(value)}
                            aria-label={`Copy ${label.toLowerCase()}`}
                        >
                            <Copy className="h-3.5 w-3.5" />
                        </Button>
                    </TooltipTrigger>
                    <TooltipContent>Copy</TooltipContent>
                </Tooltip>
            </div>
        </div>
    );
}

function DatabaseDetailsDialog({
    database,
    canViewPassword,
}: {
    database: ServerDatabaseEntry;
    canViewPassword: boolean;
}) {
    const endpoint = database.host
        ? `${database.host.host}:${database.host.port}`
        : '—';
    const hasPassword = canViewPassword && database.password !== null;
    const connectionUrl =
        database.host && hasPassword
            ? `mysql://${encodeURIComponent(database.username)}:${encodeURIComponent(database.password ?? '')}@${database.host.host}:${database.host.port}/${encodeURIComponent(database.database)}`
            : null;
    const jdbcUrl = database.host
        ? `jdbc:mysql://${database.host.host}:${database.host.port}/${database.database}`
        : null;

    return (
        <Dialog>
            <Tooltip>
                <TooltipTrigger asChild>
                    <DialogTrigger asChild>
                        <Button
                            variant="ghost"
                            size="icon"
                            className="h-8 w-8 text-muted-foreground"
                            aria-label="View connection details"
                        >
                            <Eye className="h-3.5 w-3.5" />
                        </Button>
                    </DialogTrigger>
                </TooltipTrigger>
                <TooltipContent>Connection details</TooltipContent>
            </Tooltip>
            <DialogContent className="sm:max-w-lg">
                <DialogHeader>
                    <DialogTitle>{database.database}</DialogTitle>
                    <DialogDescription>
                        Connection details for this database
                        {database.host ? ` on ${database.host.name}` : ''}.
                    </DialogDescription>
                </DialogHeader>
                <div className="space-y-2.5">
                    <DetailRow label="Endpoint" value={endpoint} />
                    <DetailRow
                        label="Database name"
                        value={database.database}
                    />
                    <DetailRow label="Username" value={database.username} />
                    {hasPassword ? (
                        <DetailRow
                            label="Password"
                            value={database.password ?? ''}
                            secret
                        />
                    ) : (
                        <div className="rounded-md bg-muted/20 px-4 py-3 text-xs text-muted-foreground">
                            You do not have permission to view this database
                            password.
                        </div>
                    )}
                    <DetailRow
                        label="Connections from"
                        value={database.remote}
                    />
                    {connectionUrl ? (
                        <DetailRow
                            label="Connection URI"
                            value={connectionUrl}
                            secret
                        />
                    ) : null}
                    {jdbcUrl ? (
                        <DetailRow label="JDBC URL" value={jdbcUrl} />
                    ) : null}
                </div>
            </DialogContent>
        </Dialog>
    );
}

function DatabaseCard({
    database,
    serverId,
    canViewPassword,
    canUpdate,
    canDelete,
}: {
    database: ServerDatabaseEntry;
    serverId: number;
    canViewPassword: boolean;
    canUpdate: boolean;
    canDelete: boolean;
}) {
    const [rotating, setRotating] = useState(false);
    const [deleting, setDeleting] = useState(false);

    const handleRotatePassword = () => {
        setRotating(true);
        router.post(
            rotatePassword.url({ server: serverId, database: database.id }),
            {},
            {
                preserveScroll: true,
                onSuccess: () => toast.success('Database password rotated.'),
                onError: (errors) =>
                    Object.values(errors).forEach((message) => {
                        toast.error(message);
                    }),
                onFinish: () => setRotating(false),
            },
        );
    };

    const handleDelete = () => {
        setDeleting(true);
        router.delete(
            destroy.url({ server: serverId, database: database.id }),
            {
                preserveScroll: true,
                onSuccess: () => toast.success('Database deleted.'),
                onError: (errors) =>
                    Object.values(errors).forEach((message) => {
                        toast.error(message);
                    }),
                onFinish: () => setDeleting(false),
            },
        );
    };

    return (
        <div className="group relative flex items-center gap-3 rounded-xl border border-border/70 bg-muted/20 px-1 py-1">
            <div className="relative flex h-14 w-14 shrink-0 items-center justify-center overflow-hidden rounded-lg bg-background text-muted-foreground shadow-xs ring-1 ring-border/60">
                <PlaceholderPattern
                    patternSize={4}
                    className="pointer-events-none absolute inset-0 size-full stroke-current opacity-[0.12]"
                />
                <Database className="relative h-4 w-4" />
            </div>
            <div className="min-w-0 flex-1 pl-2">
                <div className="flex flex-wrap items-center gap-2">
                    <code className="truncate text-sm font-medium text-foreground">
                        {database.database}
                    </code>
                    {database.host ? (
                        <span className="inline-flex shrink-0 items-center rounded-full bg-primary/10 px-2 py-0.5 text-[11px] font-medium text-primary">
                            {database.host.host}:{database.host.port}
                        </span>
                    ) : null}
                    <span className="inline-flex shrink-0 items-center rounded-full bg-muted px-2 py-0.5 text-[11px] font-medium text-muted-foreground">
                        From: {database.remote}
                    </span>
                </div>
                <div className="mt-0.5 flex items-center gap-2 text-xs text-muted-foreground">
                    <code className="truncate">{database.username}</code>
                    {database.host ? (
                        <>
                            <span>·</span>
                            <span className="truncate">
                                {database.host.name}
                            </span>
                        </>
                    ) : null}
                </div>
            </div>
            <div className="flex items-center gap-1 pr-2">
                <DatabaseDetailsDialog
                    database={database}
                    canViewPassword={canViewPassword}
                />

                {canUpdate && (
                    <AlertDialog>
                        <Tooltip>
                            <TooltipTrigger asChild>
                                <AlertDialogTrigger asChild>
                                    <Button
                                        variant="ghost"
                                        size="icon"
                                        className="h-8 w-8 text-muted-foreground"
                                        disabled={rotating}
                                        aria-label="Rotate database password"
                                    >
                                        {rotating ? (
                                            <Spinner className="h-3.5 w-3.5" />
                                        ) : (
                                            <RefreshCw className="h-3.5 w-3.5" />
                                        )}
                                    </Button>
                                </AlertDialogTrigger>
                            </TooltipTrigger>
                            <TooltipContent>Rotate password</TooltipContent>
                        </Tooltip>
                        <AlertDialogContent>
                            <AlertDialogHeader>
                                <AlertDialogTitle>
                                    Rotate password for {database.database}
                                </AlertDialogTitle>
                                <AlertDialogDescription>
                                    A new password will be generated immediately
                                    and existing connections using the old
                                    password will stop working.
                                </AlertDialogDescription>
                            </AlertDialogHeader>
                            <AlertDialogFooter>
                                <AlertDialogCancel>Cancel</AlertDialogCancel>
                                <AlertDialogAction
                                    onClick={handleRotatePassword}
                                >
                                    Rotate password
                                </AlertDialogAction>
                            </AlertDialogFooter>
                        </AlertDialogContent>
                    </AlertDialog>
                )}

                {canDelete && (
                    <AlertDialog>
                        <Tooltip>
                            <TooltipTrigger asChild>
                                <AlertDialogTrigger asChild>
                                    <Button
                                        variant="ghost"
                                        size="icon"
                                        className="h-8 w-8 text-muted-foreground hover:text-destructive"
                                        disabled={deleting}
                                        aria-label="Delete database"
                                    >
                                        {deleting ? (
                                            <Spinner className="h-3.5 w-3.5" />
                                        ) : (
                                            <Trash2 className="h-3.5 w-3.5" />
                                        )}
                                    </Button>
                                </AlertDialogTrigger>
                            </TooltipTrigger>
                            <TooltipContent>Delete database</TooltipContent>
                        </Tooltip>
                        <AlertDialogContent>
                            <AlertDialogHeader>
                                <AlertDialogTitle>
                                    Delete {database.database}
                                </AlertDialogTitle>
                                <AlertDialogDescription>
                                    This database and all of its stored data
                                    will be permanently deleted and cannot be
                                    recovered.
                                </AlertDialogDescription>
                            </AlertDialogHeader>
                            <AlertDialogFooter>
                                <AlertDialogCancel>Cancel</AlertDialogCancel>
                                <AlertDialogAction onClick={handleDelete}>
                                    Delete
                                </AlertDialogAction>
                            </AlertDialogFooter>
                        </AlertDialogContent>
                    </AlertDialog>
                )}
            </div>
        </div>
    );
}

function CreateDatabaseDialog({
    serverId,
    canCreate,
    databaseLimit,
    currentCount,
    hosts,
}: {
    serverId: number;
    canCreate: boolean;
    databaseLimit: number;
    currentCount: number;
    hosts: DatabaseHostEntry[];
}) {
    const [open, setOpen] = useState(false);
    const eligibleHosts = hosts.filter((host) => host.has_capacity);
    const form = useForm({
        database: '',
        remote: '%',
        database_host_id: eligibleHosts[0]?.id
            ? String(eligibleHosts[0].id)
            : '',
    });

    const handleOpenChange = (nextOpen: boolean) => {
        setOpen(nextOpen);
        if (
            nextOpen &&
            !eligibleHosts.some(
                (host) => String(host.id) === form.data.database_host_id,
            )
        ) {
            form.setData(
                'database_host_id',
                eligibleHosts[0] ? String(eligibleHosts[0].id) : '',
            );
        }
    };

    const handleSubmit = (event: React.FormEvent<HTMLFormElement>) => {
        event.preventDefault();
        form.post(store.url(serverId), {
            preserveScroll: true,
            onSuccess: () => {
                form.reset('database');
                setOpen(false);
                toast.success('Database created.');
            },
            onError: (errors) =>
                Object.values(errors).forEach((message) => {
                    toast.error(message);
                }),
        });
    };

    const disabledReason =
        databaseLimit <= 0
            ? 'Databases are disabled for this server'
            : currentCount >= databaseLimit
              ? `Database limit of ${databaseLimit} reached`
              : eligibleHosts.length === 0
                ? 'No database hosts with available capacity'
                : undefined;

    return (
        <Dialog open={open} onOpenChange={handleOpenChange}>
            <DialogTrigger asChild>
                <Button size="sm" disabled={!canCreate} title={disabledReason}>
                    <Plus className="h-4 w-4" />
                    Create database
                </Button>
            </DialogTrigger>
            <DialogContent>
                <form onSubmit={handleSubmit}>
                    <DialogHeader>
                        <DialogTitle>Create database</DialogTitle>
                        <DialogDescription>
                            Provision a new MySQL database for this server.
                            {databaseLimit > 0 &&
                                ` ${currentCount} of ${databaseLimit} databases used.`}
                        </DialogDescription>
                    </DialogHeader>
                    <div className="mt-4 space-y-4">
                        <div className="grid gap-2">
                            <Label htmlFor="database-name">Database name</Label>
                            <div className="flex items-center">
                                <span className="inline-flex h-9 items-center rounded-l-md border border-r-0 border-input bg-muted px-3 font-mono text-xs text-muted-foreground">
                                    s{serverId}_
                                </span>
                                <Input
                                    id="database-name"
                                    className="rounded-l-none"
                                    value={form.data.database}
                                    onChange={(event) =>
                                        form.setData(
                                            'database',
                                            event.target.value,
                                        )
                                    }
                                    placeholder="game_data"
                                    maxLength={48}
                                    required
                                />
                            </div>
                            <p className="text-xs text-muted-foreground">
                                Letters, numbers, and underscores only.
                            </p>
                            <InputError message={form.errors.database} />
                        </div>

                        <div className="grid gap-2">
                            <Label htmlFor="database-remote">
                                Connections from
                            </Label>
                            <Input
                                id="database-remote"
                                value={form.data.remote}
                                onChange={(event) =>
                                    form.setData('remote', event.target.value)
                                }
                                placeholder="%"
                                maxLength={255}
                            />
                            <p className="text-xs text-muted-foreground">
                                Leave as % to allow connections from any IP
                                address.
                            </p>
                            <InputError message={form.errors.remote} />
                        </div>

                        <div className="grid gap-2">
                            <Label htmlFor="database-host">Database host</Label>
                            <Select
                                value={form.data.database_host_id}
                                onValueChange={(value) =>
                                    form.setData('database_host_id', value)
                                }
                            >
                                <SelectTrigger id="database-host">
                                    <SelectValue placeholder="Choose a database host" />
                                </SelectTrigger>
                                <SelectContent>
                                    {hosts.map((host) => (
                                        <SelectItem
                                            key={host.id}
                                            value={String(host.id)}
                                            disabled={!host.has_capacity}
                                        >
                                            {host.name} ({host.host}:{host.port}
                                            )
                                            {!host.has_capacity
                                                ? ' — Full'
                                                : ''}
                                        </SelectItem>
                                    ))}
                                </SelectContent>
                            </Select>
                            <InputError
                                message={form.errors.database_host_id}
                            />
                        </div>
                    </div>
                    <DialogFooter className="mt-6">
                        <Button
                            type="submit"
                            disabled={
                                form.processing || !form.data.database_host_id
                            }
                        >
                            {form.processing && <Spinner />}
                            Create database
                        </Button>
                    </DialogFooter>
                </form>
            </DialogContent>
        </Dialog>
    );
}

export default function ServerDatabases({
    server,
    databases,
    hosts,
    canViewPassword,
}: Props) {
    const { serverAccess } = usePage().props;
    const canCreatePermission = hasServerPermission(
        serverAccess,
        'database.create',
    );
    const canUpdate = hasServerPermission(serverAccess, 'database.update');
    const canDelete = hasServerPermission(serverAccess, 'database.delete');
    const hasEligibleHost = hosts.some((host) => host.has_capacity);

    const breadcrumbs: BreadcrumbItem[] = [
        { title: 'Home', href: home() },
        { title: server.name, href: serverConsole.url(server.id) },
        { title: 'Databases', href: `/server/${server.id}/databases` },
    ];

    const canCreate =
        server.database_limit > 0 &&
        databases.length < server.database_limit &&
        hasEligibleHost;

    return (
        <AppLayout breadcrumbs={breadcrumbs}>
            <Head title={`${server.name} — Databases`} />

            <div className="px-4 py-6">
                <Heading
                    title="Databases"
                    description="Create and manage databases for this server."
                />

                <div className="space-y-4">
                    <div className="rounded-md bg-sidebar p-1">
                        <div className="rounded-md border border-sidebar-accent bg-background p-6">
                            <div className="flex items-center justify-between gap-4">
                                <Heading
                                    variant="small"
                                    title="Server databases"
                                    description={
                                        server.database_limit <= 0
                                            ? 'Databases are disabled for this server. Ask an administrator to increase the limit.'
                                            : `${databases.length} of ${server.database_limit} databases used.`
                                    }
                                />
                                {canCreatePermission && (
                                    <CreateDatabaseDialog
                                        serverId={server.id}
                                        canCreate={canCreate}
                                        databaseLimit={server.database_limit}
                                        currentCount={databases.length}
                                        hosts={hosts}
                                    />
                                )}
                            </div>

                            {databases.length > 0 ? (
                                <div className="mt-4 grid gap-2">
                                    {databases.map((database) => (
                                        <DatabaseCard
                                            key={database.id}
                                            database={database}
                                            serverId={server.id}
                                            canViewPassword={canViewPassword}
                                            canUpdate={canUpdate}
                                            canDelete={canDelete}
                                        />
                                    ))}
                                </div>
                            ) : (
                                <div className="mt-4 rounded-xl border border-dashed border-sidebar-border/70 px-4 py-6 text-center dark:border-sidebar-border">
                                    <p className="text-xs text-muted-foreground">
                                        {server.database_limit <= 0
                                            ? 'Databases are not enabled for this server.'
                                            : !hasEligibleHost
                                              ? 'No database hosts are currently available for this server.'
                                              : 'No databases yet. Create one to store data for your server.'}
                                    </p>
                                </div>
                            )}
                        </div>
                    </div>
                </div>
            </div>
        </AppLayout>
    );
}
