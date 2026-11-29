import { Head, Link, router, useForm } from '@inertiajs/react';
import {
    BookOpen,
    Check,
    Copy,
    Ellipsis,
    KeyRound,
    Plus,
    ShieldAlert,
    ShieldCheck,
    ShieldOff,
    Trash2,
} from 'lucide-react';
import { useMemo, useRef, useState } from 'react';
import type { FormEvent } from 'react';
import { ConfirmDeleteDialog, DataTable } from '@/components/admin/data-table';
import type { Column, PaginatedData } from '@/components/admin/data-table';
import {
    PermissionMatrix,
    type ApiKeyItem,
    type ApiPermissionGroup,
} from '@/components/api/permission-matrix';
import InputError from '@/components/input-error';
import { Button, buttonVariants } from '@/components/ui/button';
import {
    Dialog,
    DialogContent,
    DialogDescription,
    DialogFooter,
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
import {
    Select,
    SelectContent,
    SelectItem,
    SelectTrigger,
    SelectValue,
} from '@/components/ui/select';
import { toast } from '@/components/ui/sonner';
import { Spinner } from '@/components/ui/spinner';
import { useClipboard } from '@/hooks/use-clipboard';
import AdminLayout from '@/layouts/admin/layout';
import AppLayout from '@/layouts/app-layout';
import { formatDate, formatRelativeTime } from '@/lib/format';
import { cn } from '@/lib/utils';
import {
    bulkDestroy,
    destroy,
    index as adminApiKeys,
    store,
    update,
} from '@/routes/admin/api-keys';
import { api as apiDocsRoute } from '@/routes/docs';
import type { BreadcrumbItem } from '@/types';

type Props = {
    apiKeys: PaginatedData<ApiKeyItem>;
    filters: { search: string; type?: string };
    permissionGroups: ApiPermissionGroup[];
    availablePermissions: string[];
    clientPermissionGroups: ApiPermissionGroup[];
    rateLimitDefaults: {
        default: number;
        max: number;
    };
    newToken?: string | null;
    newTokenName?: string | null;
};

type ApiKeyFormData = {
    name: string;
    permissions: string[];
    allowed_ips: string;
    rate_limit: string;
    expires_at: string;
};

const breadcrumbs: BreadcrumbItem[] = [
    { title: 'Admin', href: '/admin' },
    { title: 'API Keys', href: adminApiKeys.url() },
];

function toDateTimeLocal(iso: string | null): string {
    if (!iso) {
        return '';
    }

    const date = new Date(iso);
    if (Number.isNaN(date.getTime())) {
        return '';
    }

    const offsetMs = date.getTimezoneOffset() * 60000;
    return new Date(date.getTime() - offsetMs).toISOString().slice(0, 16);
}

export default function AdminApiKeys({
    apiKeys,
    filters,
    permissionGroups,
    availablePermissions,
    clientPermissionGroups,
    rateLimitDefaults,
    newToken,
    newTokenName,
}: Props) {
    const [, copyToClipboard] = useClipboard();
    const [copiedToken, setCopiedToken] = useState(false);
    const [search, setSearch] = useState(filters.search ?? '');
    const [typeFilter, setTypeFilter] = useState(filters.type || 'all');
    const [createOpen, setCreateOpen] = useState(false);
    const [editingKey, setEditingKey] = useState<ApiKeyItem | null>(null);
    const [deletingKey, setDeletingKey] = useState<ApiKeyItem | null>(null);
    const [deleteLoading, setDeleteLoading] = useState(false);
    const [submitting, setSubmitting] = useState(false);
    const submitStart = useRef(0);

    const clientAvailablePermissions = useMemo(
        () =>
            clientPermissionGroups.flatMap((group) =>
                group.permissions.map((permission) => permission.key),
            ),
        [clientPermissionGroups],
    );

    const createForm = useForm<ApiKeyFormData>({
        name: '',
        permissions: [...availablePermissions],
        allowed_ips: '',
        rate_limit: '',
        expires_at: '',
    });

    const editForm = useForm<ApiKeyFormData>({
        name: '',
        permissions: [],
        allowed_ips: '',
        rate_limit: '',
        expires_at: '',
    });

    const applyFilters = (nextSearch: string, nextType: string) => {
        router.get(
            adminApiKeys.url({
                query: {
                    ...(nextSearch ? { search: nextSearch } : {}),
                    ...(nextType && nextType !== 'all'
                        ? { type: nextType }
                        : {}),
                },
            }),
            {},
            { preserveState: true, replace: true },
        );
    };

    const handleCopyToken = async (token: string) => {
        const ok = await copyToClipboard(token);
        if (ok) {
            setCopiedToken(true);
            toast.success('Application API token copied.');
            setTimeout(() => setCopiedToken(false), 2000);
        }
    };

    const handleCreateSubmit = (event: FormEvent) => {
        event.preventDefault();
        submitStart.current = Date.now();
        setSubmitting(true);

        createForm.post(store.url(), {
            preserveScroll: true,
            onSuccess: () => {
                setCreateOpen(false);
                createForm.reset();
                toast.success('Application API key created.');
            },
            onError: () => {
                toast.error('Please review the API key configuration.');
            },
            onFinish: () => {
                const elapsed = Date.now() - submitStart.current;
                setTimeout(
                    () => setSubmitting(false),
                    Math.max(0, 450 - elapsed),
                );
            },
        });
    };

    const openEditModal = (key: ApiKeyItem) => {
        const available =
            key.type === 'application'
                ? availablePermissions
                : clientAvailablePermissions;

        setEditingKey(key);
        editForm.setData({
            name: key.name,
            permissions: key.permissions.includes('*')
                ? [...available]
                : [...key.permissions],
            allowed_ips: (key.allowed_ips ?? []).join(', '),
            rate_limit: key.rate_limit ? String(key.rate_limit) : '',
            expires_at: toDateTimeLocal(key.expires_at),
        });
        editForm.clearErrors();
    };

    const handleEditSubmit = (event: FormEvent) => {
        event.preventDefault();
        if (!editingKey) {
            return;
        }

        submitStart.current = Date.now();
        setSubmitting(true);

        editForm.patch(update.url(editingKey.id), {
            preserveScroll: true,
            onSuccess: () => {
                setEditingKey(null);
                toast.success('API key updated.');
            },
            onError: () => {
                toast.error('Unable to update API key.');
            },
            onFinish: () => {
                const elapsed = Date.now() - submitStart.current;
                setTimeout(
                    () => setSubmitting(false),
                    Math.max(0, 450 - elapsed),
                );
            },
        });
    };

    const toggleRevoke = (key: ApiKeyItem) => {
        router.patch(
            update.url(key.id),
            { revoked: !key.is_revoked },
            {
                preserveScroll: true,
                onSuccess: () => {
                    toast.success(
                        key.is_revoked
                            ? 'API key restored.'
                            : 'API key revoked.',
                    );
                },
            },
        );
    };

    const confirmDelete = () => {
        if (!deletingKey) {
            return;
        }

        setDeleteLoading(true);
        router.delete(destroy.url(deletingKey.id), {
            preserveScroll: true,
            onSuccess: () => {
                setDeletingKey(null);
                toast.success('API key deleted.');
            },
            onError: () => {
                toast.error('Unable to delete API key.');
            },
            onFinish: () => {
                setDeleteLoading(false);
            },
        });
    };

    const columns: Column<ApiKeyItem>[] = [
        {
            label: 'Key',
            width: 'w-[44%] min-w-0 pr-4',
            render: (key) => (
                <div className="min-w-0">
                    <div className="flex items-center gap-2">
                        <p className="truncate text-sm font-medium text-foreground">
                            {key.name}
                        </p>
                        <span
                            className={cn(
                                'inline-flex shrink-0 items-center rounded-full px-2 py-0.5 text-[10px] font-medium',
                                key.type === 'application'
                                    ? 'bg-primary/10 text-primary'
                                    : 'bg-muted text-muted-foreground',
                            )}
                        >
                            {key.type === 'application'
                                ? 'Application'
                                : 'Client'}
                        </span>
                    </div>
                    <code className="mt-0.5 block truncate font-mono text-[11px] text-muted-foreground">
                        {key.masked_token}
                    </code>
                </div>
            ),
        },
        {
            label: 'Owner',
            width: 'w-[28%] min-w-0 pr-4',
            render: (key) => (
                <div className="min-w-0">
                    <p className="truncate text-xs font-medium text-foreground">
                        {key.user?.name ?? 'Unknown'}
                    </p>
                    <p className="truncate text-[11px] text-muted-foreground">
                        {key.user?.email ?? '—'}
                    </p>
                </div>
            ),
        },
        {
            label: 'Access & Status',
            width: 'flex-1 min-w-0 pr-3',
            render: (key) => (
                <div className="flex flex-wrap items-center gap-x-2 gap-y-1">
                    <span
                        className={cn(
                            'inline-flex items-center rounded-full px-2 py-0.5 text-[11px] font-medium',
                            key.is_active
                                ? 'bg-emerald-500/10 text-emerald-500'
                                : 'bg-destructive/10 text-destructive',
                        )}
                    >
                        {key.is_revoked
                            ? 'Revoked'
                            : key.is_expired
                              ? 'Expired'
                              : 'Active'}
                    </span>
                    <span className="text-xs text-muted-foreground">
                        {key.permissions.includes('*')
                            ? 'Full access'
                            : `${key.permissions.length} granted`}
                    </span>
                    <span
                        className="text-[11px] text-muted-foreground/75"
                        title={
                            key.last_used_at
                                ? formatDate(key.last_used_at, true)
                                : undefined
                        }
                    >
                        ·{' '}
                        {key.last_used_at
                            ? formatRelativeTime(key.last_used_at)
                            : 'Never used'}
                    </span>
                </div>
            ),
        },
    ];

    return (
        <AppLayout breadcrumbs={breadcrumbs}>
            <Head title="API Keys" />

            <AdminLayout
                title="API Keys"
                description="Issue Application API keys with granular admin rights and audit Client API tokens across the panel."
            >
                <div className="space-y-4">
                    {newToken ? (
                        <div className="rounded-md bg-sidebar p-1">
                            <div className="rounded-md border border-brand/40 bg-background p-4">
                                <p className="flex items-center gap-1.5 text-xs font-semibold text-foreground">
                                    <ShieldAlert className="h-4 w-4 text-brand" />
                                    One-time Application API secret for{' '}
                                    {newTokenName ?? 'new key'}
                                </p>
                                <p className="mt-1 text-xs text-muted-foreground">
                                    Save this token securely now. It grants
                                    authenticated access to{' '}
                                    <code className="font-mono">
                                        /api/v1/application/*
                                    </code>{' '}
                                    and will never be displayed again.
                                </p>
                                <div className="mt-3 flex items-center gap-2">
                                    <code className="flex-1 overflow-x-auto rounded-md border border-border/70 bg-muted/30 px-3 py-2 font-mono text-xs text-foreground">
                                        {newToken}
                                    </code>
                                    <Button
                                        type="button"
                                        variant="outline"
                                        size="sm"
                                        onClick={() =>
                                            handleCopyToken(newToken)
                                        }
                                    >
                                        {copiedToken ? (
                                            <Check className="h-3.5 w-3.5 text-emerald-500" />
                                        ) : (
                                            <Copy className="h-3.5 w-3.5" />
                                        )}
                                        {copiedToken ? 'Copied' : 'Copy'}
                                    </Button>
                                </div>
                            </div>
                        </div>
                    ) : null}

                    <DataTable
                        data={apiKeys}
                        columns={columns}
                        searchValue={search}
                        onSearch={(value) => {
                            setSearch(value);
                            applyFilters(value, typeFilter);
                        }}
                        bulkDeleteUrl={bulkDestroy.url()}
                        entityName="API key"
                        emptyMessage="No API keys created yet."
                        emptySearchMessage="No API keys match the current filter."
                        onRowClick={openEditModal}
                        actions={
                            <div className="flex items-center gap-1.5">
                                <Select
                                    value={typeFilter}
                                    onValueChange={(value) => {
                                        setTypeFilter(value);
                                        applyFilters(search, value);
                                    }}
                                >
                                    <SelectTrigger className="h-7 w-28 text-xs">
                                        <SelectValue placeholder="All scopes" />
                                    </SelectTrigger>
                                    <SelectContent>
                                        <SelectItem value="all">
                                            All scopes
                                        </SelectItem>
                                        <SelectItem value="application">
                                            Application
                                        </SelectItem>
                                        <SelectItem value="client">
                                            Client
                                        </SelectItem>
                                    </SelectContent>
                                </Select>

                                <Link
                                    href={apiDocsRoute.url()}
                                    title="API Documentation"
                                    aria-label="API Documentation"
                                    className={cn(
                                        buttonVariants({
                                            variant: 'outline',
                                            size: 'icon',
                                        }),
                                        'h-7 w-7 shrink-0',
                                    )}
                                >
                                    <BookOpen className="h-3.5 w-3.5" />
                                </Link>

                                <Button
                                    type="button"
                                    size="table"
                                    className="shrink-0"
                                    onClick={() => {
                                        createForm.clearErrors();
                                        setCreateOpen(true);
                                    }}
                                >
                                    <Plus className="h-3.5 w-3.5" />
                                    New key
                                </Button>
                            </div>
                        }
                        rowMenu={(key) => (
                            <DropdownMenu>
                                <DropdownMenuTrigger asChild>
                                    <Button
                                        type="button"
                                        variant="ghost"
                                        size="icon"
                                        className="h-7 w-7 text-muted-foreground"
                                    >
                                        <Ellipsis className="h-4 w-4" />
                                    </Button>
                                </DropdownMenuTrigger>
                                <DropdownMenuContent align="end">
                                    <DropdownMenuItem
                                        onClick={() => openEditModal(key)}
                                    >
                                        <KeyRound className="h-3.5 w-3.5" />
                                        Edit permissions
                                    </DropdownMenuItem>
                                    <DropdownMenuItem
                                        onClick={() => toggleRevoke(key)}
                                    >
                                        {key.is_revoked ? (
                                            <>
                                                <ShieldCheck className="h-3.5 w-3.5" />
                                                Restore key
                                            </>
                                        ) : (
                                            <>
                                                <ShieldOff className="h-3.5 w-3.5" />
                                                Revoke key
                                            </>
                                        )}
                                    </DropdownMenuItem>
                                    <DropdownMenuItem
                                        className="text-destructive focus:text-destructive"
                                        onClick={() => setDeletingKey(key)}
                                    >
                                        <Trash2 className="h-3.5 w-3.5" />
                                        Delete
                                    </DropdownMenuItem>
                                </DropdownMenuContent>
                            </DropdownMenu>
                        )}
                    />
                </div>
            </AdminLayout>

            {/* Create Application Key Dialog */}
            <Dialog open={createOpen} onOpenChange={setCreateOpen}>
                <DialogContent className="max-h-[90vh] overflow-y-auto sm:max-w-3xl">
                    <DialogHeader>
                        <DialogTitle>Create Application API key</DialogTitle>
                        <DialogDescription>
                            Application API keys carry administrator privileges
                            scoped to the exact permissions selected below.
                        </DialogDescription>
                    </DialogHeader>

                    <form onSubmit={handleCreateSubmit} className="space-y-5">
                        <div className="grid gap-4 sm:grid-cols-2">
                            <div className="grid gap-2">
                                <Label htmlFor="admin-create-name">
                                    Description / Integration Name
                                </Label>
                                <Input
                                    id="admin-create-name"
                                    value={createForm.data.name}
                                    onChange={(e) =>
                                        createForm.setData(
                                            'name',
                                            e.target.value,
                                        )
                                    }
                                    placeholder="e.g. Billing Provisioner"
                                    required
                                />
                                <InputError message={createForm.errors.name} />
                            </div>

                            <div className="grid gap-2">
                                <Label htmlFor="admin-create-ips">
                                    Allowed IPs / CIDRs (optional)
                                </Label>
                                <Input
                                    id="admin-create-ips"
                                    value={createForm.data.allowed_ips}
                                    onChange={(e) =>
                                        createForm.setData(
                                            'allowed_ips',
                                            e.target.value,
                                        )
                                    }
                                    placeholder="e.g. 198.51.100.10, 10.20.0.0/16"
                                />
                                <InputError
                                    message={createForm.errors.allowed_ips}
                                />
                            </div>

                            <div className="grid gap-2">
                                <Label htmlFor="admin-create-expiry">
                                    Expiration (optional)
                                </Label>
                                <Input
                                    id="admin-create-expiry"
                                    type="datetime-local"
                                    value={createForm.data.expires_at}
                                    onChange={(e) =>
                                        createForm.setData(
                                            'expires_at',
                                            e.target.value,
                                        )
                                    }
                                />
                                <InputError
                                    message={createForm.errors.expires_at}
                                />
                            </div>

                            <div className="grid gap-2">
                                <Label htmlFor="admin-create-rate">
                                    Rate limit req/min (default{' '}
                                    {rateLimitDefaults.default}, max{' '}
                                    {rateLimitDefaults.max})
                                </Label>
                                <Input
                                    id="admin-create-rate"
                                    type="number"
                                    min={1}
                                    max={rateLimitDefaults.max}
                                    value={createForm.data.rate_limit}
                                    onChange={(e) =>
                                        createForm.setData(
                                            'rate_limit',
                                            e.target.value,
                                        )
                                    }
                                    placeholder={String(
                                        rateLimitDefaults.default,
                                    )}
                                />
                                <InputError
                                    message={createForm.errors.rate_limit}
                                />
                            </div>
                        </div>

                        <PermissionMatrix
                            idPrefix="admin-create-key"
                            groups={permissionGroups}
                            available={availablePermissions}
                            selected={createForm.data.permissions}
                            onChange={(permissions) =>
                                createForm.setData('permissions', permissions)
                            }
                        />
                        <InputError message={createForm.errors.permissions} />

                        <DialogFooter>
                            <Button
                                type="button"
                                variant="outline"
                                onClick={() => setCreateOpen(false)}
                            >
                                Cancel
                            </Button>
                            <Button
                                type="submit"
                                disabled={
                                    submitting ||
                                    createForm.processing ||
                                    createForm.data.permissions.length === 0
                                }
                            >
                                {(submitting || createForm.processing) && (
                                    <Spinner />
                                )}
                                Generate Application Key
                            </Button>
                        </DialogFooter>
                    </form>
                </DialogContent>
            </Dialog>

            {/* Edit Dialog */}
            <Dialog
                open={editingKey !== null}
                onOpenChange={(open) => {
                    if (!open) {
                        setEditingKey(null);
                    }
                }}
            >
                <DialogContent className="max-h-[90vh] overflow-y-auto sm:max-w-3xl">
                    <DialogHeader>
                        <DialogTitle>
                            Edit {editingKey?.type} key: {editingKey?.name}
                        </DialogTitle>
                        <DialogDescription>
                            Owner: {editingKey?.user?.email ?? 'Unknown'} ·
                            Identifier: {editingKey?.identifier}
                        </DialogDescription>
                    </DialogHeader>

                    <form onSubmit={handleEditSubmit} className="space-y-5">
                        <div className="grid gap-4 sm:grid-cols-2">
                            <div className="grid gap-2">
                                <Label htmlFor="admin-edit-name">
                                    Description
                                </Label>
                                <Input
                                    id="admin-edit-name"
                                    value={editForm.data.name}
                                    onChange={(e) =>
                                        editForm.setData('name', e.target.value)
                                    }
                                    required
                                />
                                <InputError message={editForm.errors.name} />
                            </div>

                            <div className="grid gap-2">
                                <Label htmlFor="admin-edit-ips">
                                    Allowed IPs / CIDRs
                                </Label>
                                <Input
                                    id="admin-edit-ips"
                                    value={editForm.data.allowed_ips}
                                    onChange={(e) =>
                                        editForm.setData(
                                            'allowed_ips',
                                            e.target.value,
                                        )
                                    }
                                />
                                <InputError
                                    message={editForm.errors.allowed_ips}
                                />
                            </div>

                            <div className="grid gap-2">
                                <Label htmlFor="admin-edit-expiry">
                                    Expiration
                                </Label>
                                <Input
                                    id="admin-edit-expiry"
                                    type="datetime-local"
                                    value={editForm.data.expires_at}
                                    onChange={(e) =>
                                        editForm.setData(
                                            'expires_at',
                                            e.target.value,
                                        )
                                    }
                                />
                                <InputError
                                    message={editForm.errors.expires_at}
                                />
                            </div>

                            <div className="grid gap-2">
                                <Label htmlFor="admin-edit-rate">
                                    Rate limit (req/min)
                                </Label>
                                <Input
                                    id="admin-edit-rate"
                                    type="number"
                                    min={1}
                                    max={rateLimitDefaults.max}
                                    value={editForm.data.rate_limit}
                                    onChange={(e) =>
                                        editForm.setData(
                                            'rate_limit',
                                            e.target.value,
                                        )
                                    }
                                />
                                <InputError
                                    message={editForm.errors.rate_limit}
                                />
                            </div>
                        </div>

                        {editingKey ? (
                            <PermissionMatrix
                                idPrefix="admin-edit-key"
                                groups={
                                    editingKey.type === 'application'
                                        ? permissionGroups
                                        : clientPermissionGroups
                                }
                                available={
                                    editingKey.type === 'application'
                                        ? availablePermissions
                                        : clientAvailablePermissions
                                }
                                selected={editForm.data.permissions}
                                onChange={(permissions) =>
                                    editForm.setData('permissions', permissions)
                                }
                            />
                        ) : null}
                        <InputError message={editForm.errors.permissions} />

                        <DialogFooter>
                            <Button
                                type="button"
                                variant="outline"
                                onClick={() => setEditingKey(null)}
                            >
                                Cancel
                            </Button>
                            <Button
                                type="submit"
                                disabled={
                                    submitting ||
                                    editForm.processing ||
                                    editForm.data.permissions.length === 0
                                }
                            >
                                {(submitting || editForm.processing) && (
                                    <Spinner />
                                )}
                                Save changes
                            </Button>
                        </DialogFooter>
                    </form>
                </DialogContent>
            </Dialog>

            {/* Delete Dialog */}
            <ConfirmDeleteDialog
                open={deletingKey !== null}
                onOpenChange={(open) => {
                    if (!open && !deleteLoading) {
                        setDeletingKey(null);
                    }
                }}
                onConfirm={confirmDelete}
                loading={deleteLoading}
                title="Delete API key?"
                description={`Permanently delete "${deletingKey?.name ?? ''}"? Any automation using this key will immediately receive 401 Unauthorized.`}
            />
        </AppLayout>
    );
}
