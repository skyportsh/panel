import { Head, Link, router, useForm } from '@inertiajs/react';
import {
    BookOpen,
    Check,
    Copy,
    KeyRound,
    Pencil,
    Plus,
    ShieldAlert,
    ShieldCheck,
    ShieldOff,
    Trash2,
} from 'lucide-react';
import { useRef, useState } from 'react';
import type { FormEvent } from 'react';
import {
    PermissionMatrix,
    type ApiKeyItem,
    type ApiPermissionGroup,
} from '@/components/api/permission-matrix';
import ConfirmPasswordDialog from '@/components/confirm-password-dialog';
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
} from '@/components/ui/alert-dialog';
import { Button, buttonVariants } from '@/components/ui/button';
import { Checkbox } from '@/components/ui/checkbox';
import {
    Dialog,
    DialogContent,
    DialogDescription,
    DialogFooter,
    DialogHeader,
    DialogTitle,
} from '@/components/ui/dialog';
import { Input } from '@/components/ui/input';
import { Label } from '@/components/ui/label';
import { PlaceholderPattern } from '@/components/ui/placeholder-pattern';
import { toast } from '@/components/ui/sonner';
import { Spinner } from '@/components/ui/spinner';
import {
    Tooltip,
    TooltipContent,
    TooltipTrigger,
} from '@/components/ui/tooltip';
import { useClipboard } from '@/hooks/use-clipboard';
import AppLayout from '@/layouts/app-layout';
import SettingsLayout from '@/layouts/settings/layout';
import { formatDate, formatRelativeTime } from '@/lib/format';
import { passwordIsConfirmed } from '@/lib/password-confirmation';
import { cn } from '@/lib/utils';
import {
    destroy,
    index as apiKeysIndex,
    store,
    update,
} from '@/routes/api-keys';
import { api as apiDocsRoute } from '@/routes/docs';
import type { BreadcrumbItem } from '@/types';

type AccessibleServer = {
    id: number;
    name: string;
    status: string;
};

type Props = {
    apiKeys: ApiKeyItem[];
    permissionGroups: ApiPermissionGroup[];
    availablePermissions: string[];
    accessibleServers: AccessibleServer[];
    rateLimitDefaults: {
        default: number;
        max: number;
    };
    newToken?: string | null;
    newTokenName?: string | null;
};

const breadcrumbs: BreadcrumbItem[] = [
    {
        title: 'API keys',
        href: apiKeysIndex.url(),
    },
];

type ApiKeyFormData = {
    name: string;
    permissions: string[];
    allowed_ips: string;
    allowed_servers: number[] | null;
    rate_limit: string;
    expires_at: string;
};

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

function toggleServerScope(
    form: {
        data: ApiKeyFormData;
        setData: (key: 'allowed_servers', value: number[] | null) => void;
    },
    serverId: number,
    checked: boolean,
) {
    const current = form.data.allowed_servers ?? [];
    const next = checked
        ? Array.from(new Set([...current, serverId]))
        : current.filter((id) => id !== serverId);

    form.setData('allowed_servers', next.length > 0 ? next : []);
}

export default function SettingsApiKeys({
    apiKeys,
    permissionGroups,
    availablePermissions,
    accessibleServers,
    rateLimitDefaults,
    newToken,
    newTokenName,
}: Props) {
    const [, copyToClipboard] = useClipboard();
    const [copiedToken, setCopiedToken] = useState(false);
    const [createOpen, setCreateOpen] = useState(false);
    const [editingKey, setEditingKey] = useState<ApiKeyItem | null>(null);
    const [deletingKey, setDeletingKey] = useState<ApiKeyItem | null>(null);
    const [submitting, setSubmitting] = useState(false);
    const submitStart = useRef(0);
    const [actionAwaitingPassword, setActionAwaitingPassword] = useState<
        (() => void) | null
    >(null);

    const withPasswordConfirmation = async (
        action: () => void,
    ): Promise<void> => {
        if (await passwordIsConfirmed()) {
            action();

            return;
        }

        setActionAwaitingPassword(() => action);
    };

    const createForm = useForm<ApiKeyFormData>({
        name: '',
        permissions: ['account.read', 'server.read'],
        allowed_ips: '',
        allowed_servers: null,
        rate_limit: '',
        expires_at: '',
    });

    const editForm = useForm<ApiKeyFormData>({
        name: '',
        permissions: [],
        allowed_ips: '',
        allowed_servers: null,
        rate_limit: '',
        expires_at: '',
    });

    const handleCopyToken = async (token: string) => {
        const ok = await copyToClipboard(token);
        if (ok) {
            setCopiedToken(true);
            toast.success('API token copied to clipboard.');
            setTimeout(() => setCopiedToken(false), 2000);
        }
    };

    const handleCreateSubmit = (event: FormEvent) => {
        event.preventDefault();
        void withPasswordConfirmation(submitCreate);
    };

    const submitCreate = () => {
        submitStart.current = Date.now();
        setSubmitting(true);

        createForm.post(store.url(), {
            preserveScroll: true,
            onSuccess: () => {
                setCreateOpen(false);
                createForm.reset();
                toast.success('Client API key created.');
            },
            onError: () => {
                toast.error('Please review the API key fields.');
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
        setEditingKey(key);
        editForm.setData({
            name: key.name,
            permissions: key.permissions.includes('*')
                ? [...availablePermissions]
                : [...key.permissions],
            allowed_ips: (key.allowed_ips ?? []).join(', '),
            allowed_servers: key.allowed_servers,
            rate_limit: key.rate_limit ? String(key.rate_limit) : '',
            expires_at: toDateTimeLocal(key.expires_at),
        });
        editForm.clearErrors();
    };

    const handleEditSubmit = (event: FormEvent) => {
        event.preventDefault();
        void withPasswordConfirmation(submitEdit);
    };

    const submitEdit = () => {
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
        void withPasswordConfirmation(() => submitToggleRevoke(key));
    };

    const submitToggleRevoke = (key: ApiKeyItem) => {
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

        router.delete(destroy.url(deletingKey.id), {
            preserveScroll: true,
            onSuccess: () => {
                setDeletingKey(null);
                toast.success('API key deleted.');
            },
        });
    };

    return (
        <AppLayout breadcrumbs={breadcrumbs}>
            <Head title="API keys" />

            <SettingsLayout
                contentClassName="max-w-3xl"
                sectionClassName="max-w-3xl space-y-6"
            >
                <div className="rounded-md bg-sidebar p-1">
                    <div className="rounded-md border border-sidebar-accent bg-background p-6">
                        <div className="flex flex-wrap items-start justify-between gap-4">
                            <Heading
                                variant="small"
                                title="Client API keys"
                                description="Generate Bearer tokens with granular permissions, server allowlists, and CIDR IP restrictions."
                            />

                            <div className="flex flex-wrap items-center gap-2">
                                <Link
                                    href={apiDocsRoute.url()}
                                    className={cn(
                                        buttonVariants({
                                            variant: 'outline',
                                            size: 'sm',
                                        }),
                                    )}
                                >
                                    <BookOpen className="h-3.5 w-3.5" />
                                    API Docs
                                </Link>
                                <Button
                                    type="button"
                                    size="sm"
                                    onClick={() => {
                                        createForm.clearErrors();
                                        setCreateOpen(true);
                                    }}
                                >
                                    <Plus className="h-3.5 w-3.5" />
                                    Create API Key
                                </Button>
                            </div>
                        </div>

                        {newToken ? (
                            <div className="mt-6 rounded-xl border border-brand/40 bg-brand/5 p-4">
                                <div className="flex items-start justify-between gap-3">
                                    <div className="space-y-1">
                                        <p className="flex items-center gap-1.5 text-xs font-semibold text-foreground">
                                            <ShieldAlert className="h-4 w-4 text-brand" />
                                            One-time API secret for{' '}
                                            {newTokenName ?? 'new key'}
                                        </p>
                                        <p className="text-xs text-muted-foreground">
                                            Copy this Bearer token now. For
                                            security, Skyport only stores its
                                            SHA-256 hash and cannot display it
                                            again.
                                        </p>
                                    </div>
                                </div>
                                <div className="mt-3 flex items-center gap-2">
                                    <code className="flex-1 overflow-x-auto rounded-md border border-border/70 bg-background px-3 py-2 font-mono text-xs text-foreground">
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
                        ) : null}

                        <div className="mt-6 space-y-3">
                            {apiKeys.length === 0 ? (
                                <div className="rounded-xl border border-dashed border-sidebar-border/70 px-4 py-8 text-center text-xs text-muted-foreground dark:border-sidebar-border">
                                    No Client API keys created yet. Create a key
                                    to automate servers via the Skyport REST
                                    API.
                                </div>
                            ) : (
                                <div className="grid gap-2.5">
                                    {apiKeys.map((key) => (
                                        <div
                                            key={key.id}
                                            className="group relative flex items-center gap-3 rounded-xl border border-border/70 bg-muted/20 px-1 py-1"
                                        >
                                            <div className="relative flex h-14 w-14 shrink-0 items-center justify-center overflow-hidden rounded-lg bg-background text-muted-foreground shadow-xs ring-1 ring-border/60">
                                                <PlaceholderPattern
                                                    patternSize={4}
                                                    className="pointer-events-none absolute inset-0 size-full stroke-current opacity-[0.12]"
                                                />
                                                <KeyRound className="relative h-4 w-4" />
                                            </div>

                                            <div className="min-w-0 flex-1 pl-1">
                                                <div className="flex flex-wrap items-center gap-2">
                                                    <p className="truncate text-sm font-medium text-foreground">
                                                        {key.name}
                                                    </p>
                                                    <span
                                                        className={cn(
                                                            'inline-flex items-center gap-1 rounded-full px-2 py-0.5 text-[11px] font-medium',
                                                            key.is_active
                                                                ? 'bg-primary/10 text-primary'
                                                                : 'bg-destructive/10 text-destructive',
                                                        )}
                                                    >
                                                        {key.is_revoked
                                                            ? 'Revoked'
                                                            : key.is_expired
                                                              ? 'Expired'
                                                              : 'Active'}
                                                    </span>
                                                    <span className="inline-flex items-center rounded-full bg-muted px-2 py-0.5 text-[11px] font-medium text-muted-foreground">
                                                        {key.permissions.includes(
                                                            '*',
                                                        )
                                                            ? 'All permissions'
                                                            : `${key.permissions.length} permissions`}
                                                    </span>
                                                    {key.allowed_servers !==
                                                    null ? (
                                                        <span className="inline-flex items-center rounded-full bg-muted px-2 py-0.5 text-[11px] font-medium text-muted-foreground">
                                                            {
                                                                key
                                                                    .allowed_servers
                                                                    .length
                                                            }{' '}
                                                            scoped servers
                                                        </span>
                                                    ) : null}
                                                </div>

                                                <div className="mt-1 flex flex-wrap items-center gap-x-3 gap-y-0.5 text-xs text-muted-foreground">
                                                    <code className="font-mono text-[11px]">
                                                        {key.masked_token}
                                                    </code>
                                                    <span>
                                                        Last used:{' '}
                                                        {key.last_used_at
                                                            ? formatRelativeTime(
                                                                  key.last_used_at,
                                                              )
                                                            : 'Never'}
                                                    </span>
                                                    {key.expires_at ? (
                                                        <span>
                                                            Expires:{' '}
                                                            {formatDate(
                                                                key.expires_at,
                                                            )}
                                                        </span>
                                                    ) : null}
                                                    {key.allowed_ips &&
                                                    key.allowed_ips.length >
                                                        0 ? (
                                                        <span>
                                                            IPs:{' '}
                                                            {key.allowed_ips.join(
                                                                ', ',
                                                            )}
                                                        </span>
                                                    ) : null}
                                                </div>
                                            </div>

                                            <div className="flex items-center gap-1 pr-2">
                                                <Tooltip>
                                                    <TooltipTrigger asChild>
                                                        <Button
                                                            type="button"
                                                            variant="ghost"
                                                            size="icon"
                                                            className="h-8 w-8 text-muted-foreground"
                                                            onClick={() =>
                                                                openEditModal(
                                                                    key,
                                                                )
                                                            }
                                                        >
                                                            <Pencil className="h-3.5 w-3.5" />
                                                        </Button>
                                                    </TooltipTrigger>
                                                    <TooltipContent>
                                                        Edit permissions &
                                                        scopes
                                                    </TooltipContent>
                                                </Tooltip>

                                                <Tooltip>
                                                    <TooltipTrigger asChild>
                                                        <Button
                                                            type="button"
                                                            variant="ghost"
                                                            size="icon"
                                                            className="h-8 w-8 text-muted-foreground"
                                                            onClick={() =>
                                                                toggleRevoke(
                                                                    key,
                                                                )
                                                            }
                                                        >
                                                            {key.is_revoked ? (
                                                                <ShieldCheck className="h-3.5 w-3.5 text-emerald-500" />
                                                            ) : (
                                                                <ShieldOff className="h-3.5 w-3.5" />
                                                            )}
                                                        </Button>
                                                    </TooltipTrigger>
                                                    <TooltipContent>
                                                        {key.is_revoked
                                                            ? 'Restore key'
                                                            : 'Revoke key'}
                                                    </TooltipContent>
                                                </Tooltip>

                                                <Tooltip>
                                                    <TooltipTrigger asChild>
                                                        <Button
                                                            type="button"
                                                            variant="ghost"
                                                            size="icon"
                                                            className="h-8 w-8 text-muted-foreground hover:text-destructive"
                                                            onClick={() =>
                                                                setDeletingKey(
                                                                    key,
                                                                )
                                                            }
                                                        >
                                                            <Trash2 className="h-3.5 w-3.5" />
                                                        </Button>
                                                    </TooltipTrigger>
                                                    <TooltipContent>
                                                        Delete API key
                                                    </TooltipContent>
                                                </Tooltip>
                                            </div>
                                        </div>
                                    ))}
                                </div>
                            )}
                        </div>
                    </div>
                </div>
            </SettingsLayout>

            {/* Create Dialog */}
            <Dialog open={createOpen} onOpenChange={setCreateOpen}>
                <DialogContent className="max-h-[90vh] overflow-y-auto sm:max-w-3xl">
                    <DialogHeader>
                        <DialogTitle>Create Client API key</DialogTitle>
                        <DialogDescription>
                            API keys can only perform actions permitted by both
                            this key and your account/subuser role.
                        </DialogDescription>
                    </DialogHeader>

                    <form onSubmit={handleCreateSubmit} className="space-y-5">
                        <div className="grid gap-4 sm:grid-cols-2">
                            <div className="grid gap-2">
                                <Label htmlFor="create-key-name">
                                    Description / Label
                                </Label>
                                <Input
                                    id="create-key-name"
                                    value={createForm.data.name}
                                    onChange={(e) =>
                                        createForm.setData(
                                            'name',
                                            e.target.value,
                                        )
                                    }
                                    placeholder="e.g. Automated Backups CI"
                                    required
                                />
                                <InputError message={createForm.errors.name} />
                            </div>

                            <div className="grid gap-2">
                                <Label htmlFor="create-key-ips">
                                    Allowed IPs / CIDRs (optional)
                                </Label>
                                <Input
                                    id="create-key-ips"
                                    value={createForm.data.allowed_ips}
                                    onChange={(e) =>
                                        createForm.setData(
                                            'allowed_ips',
                                            e.target.value,
                                        )
                                    }
                                    placeholder="e.g. 203.0.113.10, 10.0.0.0/8"
                                />
                                <InputError
                                    message={createForm.errors.allowed_ips}
                                />
                            </div>

                            <div className="grid gap-2">
                                <Label htmlFor="create-key-expiry">
                                    Expiration (optional)
                                </Label>
                                <Input
                                    id="create-key-expiry"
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
                                <Label htmlFor="create-key-rate">
                                    Custom rate limit req/min (default{' '}
                                    {rateLimitDefaults.default}, max{' '}
                                    {rateLimitDefaults.max})
                                </Label>
                                <Input
                                    id="create-key-rate"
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

                        {accessibleServers.length > 0 ? (
                            <div className="space-y-2 rounded-lg border border-border/70 bg-muted/20 p-3">
                                <div className="flex items-center justify-between">
                                    <Label className="text-xs font-semibold">
                                        Server scope
                                    </Label>
                                    <label className="flex cursor-pointer items-center gap-2 text-xs text-muted-foreground">
                                        <Checkbox
                                            checked={
                                                createForm.data
                                                    .allowed_servers === null
                                            }
                                            onCheckedChange={(checked) =>
                                                createForm.setData(
                                                    'allowed_servers',
                                                    checked
                                                        ? null
                                                        : accessibleServers.map(
                                                              (s) => s.id,
                                                          ),
                                                )
                                            }
                                        />
                                        All accessible servers
                                    </label>
                                </div>
                                {createForm.data.allowed_servers !== null ? (
                                    <div className="relative grid max-h-32 gap-1.5 overflow-y-auto pt-1 sm:grid-cols-2">
                                        {accessibleServers.map((server) => (
                                            <label
                                                key={server.id}
                                                className="flex cursor-pointer items-center gap-2 rounded border border-border/50 bg-background px-2 py-1.5 text-xs"
                                            >
                                                <Checkbox
                                                    checked={(
                                                        createForm.data
                                                            .allowed_servers ??
                                                        []
                                                    ).includes(server.id)}
                                                    onCheckedChange={(
                                                        checked,
                                                    ) =>
                                                        toggleServerScope(
                                                            createForm,
                                                            server.id,
                                                            Boolean(checked),
                                                        )
                                                    }
                                                />
                                                <span className="truncate font-medium">
                                                    {server.name}
                                                </span>
                                                <span className="ml-auto font-mono text-[10px] text-muted-foreground">
                                                    #{server.id}
                                                </span>
                                            </label>
                                        ))}
                                    </div>
                                ) : null}
                                {createForm.data.allowed_servers !== null &&
                                createForm.data.allowed_servers.length === 0 ? (
                                    <p className="text-xs text-destructive">
                                        Select at least one server or enable
                                        &ldquo;All accessible servers&rdquo;.
                                    </p>
                                ) : null}
                                <InputError
                                    message={createForm.errors.allowed_servers}
                                />
                            </div>
                        ) : null}

                        <div className="space-y-2">
                            <Label className="text-xs font-semibold">
                                Granular permissions
                            </Label>
                            <PermissionMatrix
                                idPrefix="create-client-key"
                                groups={permissionGroups}
                                available={availablePermissions}
                                selected={createForm.data.permissions}
                                onChange={(permissions) =>
                                    createForm.setData(
                                        'permissions',
                                        permissions,
                                    )
                                }
                            />
                            <InputError
                                message={createForm.errors.permissions}
                            />
                        </div>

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
                                    createForm.data.permissions.length === 0 ||
                                    (createForm.data.allowed_servers !== null &&
                                        createForm.data.allowed_servers
                                            .length === 0)
                                }
                            >
                                {(submitting || createForm.processing) && (
                                    <Spinner />
                                )}
                                Generate API Key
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
                            Edit API key: {editingKey?.name}
                        </DialogTitle>
                        <DialogDescription>
                            Changes take effect immediately and evict edge
                            authentication caches.
                        </DialogDescription>
                    </DialogHeader>

                    <form onSubmit={handleEditSubmit} className="space-y-5">
                        <div className="grid gap-4 sm:grid-cols-2">
                            <div className="grid gap-2">
                                <Label htmlFor="edit-key-name">
                                    Description / Label
                                </Label>
                                <Input
                                    id="edit-key-name"
                                    value={editForm.data.name}
                                    onChange={(e) =>
                                        editForm.setData('name', e.target.value)
                                    }
                                    required
                                />
                                <InputError message={editForm.errors.name} />
                            </div>

                            <div className="grid gap-2">
                                <Label htmlFor="edit-key-ips">
                                    Allowed IPs / CIDRs
                                </Label>
                                <Input
                                    id="edit-key-ips"
                                    value={editForm.data.allowed_ips}
                                    onChange={(e) =>
                                        editForm.setData(
                                            'allowed_ips',
                                            e.target.value,
                                        )
                                    }
                                    placeholder="Leave blank for any IP"
                                />
                                <InputError
                                    message={editForm.errors.allowed_ips}
                                />
                            </div>

                            <div className="grid gap-2">
                                <Label htmlFor="edit-key-expiry">
                                    Expiration
                                </Label>
                                <Input
                                    id="edit-key-expiry"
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
                                <Label htmlFor="edit-key-rate">
                                    Rate limit (req/min)
                                </Label>
                                <Input
                                    id="edit-key-rate"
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

                        {accessibleServers.length > 0 ? (
                            <div className="space-y-2 rounded-lg border border-border/70 bg-muted/20 p-3">
                                <div className="flex items-center justify-between">
                                    <Label className="text-xs font-semibold">
                                        Server scope
                                    </Label>
                                    <label className="flex cursor-pointer items-center gap-2 text-xs text-muted-foreground">
                                        <Checkbox
                                            checked={
                                                editForm.data
                                                    .allowed_servers === null
                                            }
                                            onCheckedChange={(checked) =>
                                                editForm.setData(
                                                    'allowed_servers',
                                                    checked
                                                        ? null
                                                        : accessibleServers.map(
                                                              (s) => s.id,
                                                          ),
                                                )
                                            }
                                        />
                                        All accessible servers
                                    </label>
                                </div>
                                {editForm.data.allowed_servers !== null ? (
                                    <div className="relative grid max-h-32 gap-1.5 overflow-y-auto pt-1 sm:grid-cols-2">
                                        {accessibleServers.map((server) => (
                                            <label
                                                key={server.id}
                                                className="flex cursor-pointer items-center gap-2 rounded border border-border/50 bg-background px-2 py-1.5 text-xs"
                                            >
                                                <Checkbox
                                                    checked={(
                                                        editForm.data
                                                            .allowed_servers ??
                                                        []
                                                    ).includes(server.id)}
                                                    onCheckedChange={(
                                                        checked,
                                                    ) =>
                                                        toggleServerScope(
                                                            editForm,
                                                            server.id,
                                                            Boolean(checked),
                                                        )
                                                    }
                                                />
                                                <span className="truncate font-medium">
                                                    {server.name}
                                                </span>
                                                <span className="ml-auto font-mono text-[10px] text-muted-foreground">
                                                    #{server.id}
                                                </span>
                                            </label>
                                        ))}
                                    </div>
                                ) : null}
                                {editForm.data.allowed_servers !== null &&
                                editForm.data.allowed_servers.length === 0 ? (
                                    <p className="text-xs text-destructive">
                                        Select at least one server or enable
                                        &ldquo;All accessible servers&rdquo;.
                                    </p>
                                ) : null}
                                <InputError
                                    message={editForm.errors.allowed_servers}
                                />
                            </div>
                        ) : null}

                        <PermissionMatrix
                            idPrefix="edit-client-key"
                            groups={permissionGroups}
                            available={availablePermissions}
                            selected={editForm.data.permissions}
                            onChange={(permissions) =>
                                editForm.setData('permissions', permissions)
                            }
                        />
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
                                    editForm.data.permissions.length === 0 ||
                                    (editForm.data.allowed_servers !== null &&
                                        editForm.data.allowed_servers.length ===
                                            0)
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

            {/* Delete Confirmation */}
            <AlertDialog
                open={deletingKey !== null}
                onOpenChange={(open) => {
                    if (!open) {
                        setDeletingKey(null);
                    }
                }}
            >
                <AlertDialogContent>
                    <AlertDialogHeader>
                        <AlertDialogTitle>Delete API key?</AlertDialogTitle>
                        <AlertDialogDescription>
                            Any scripts or services authenticating with{' '}
                            <span className="font-medium text-foreground">
                                {deletingKey?.name}
                            </span>{' '}
                            will immediately lose access.
                        </AlertDialogDescription>
                    </AlertDialogHeader>
                    <AlertDialogFooter>
                        <AlertDialogCancel>Cancel</AlertDialogCancel>
                        <AlertDialogAction
                            onClick={confirmDelete}
                            className="bg-destructive text-destructive-foreground hover:bg-destructive/90"
                        >
                            Delete key
                        </AlertDialogAction>
                    </AlertDialogFooter>
                </AlertDialogContent>
            </AlertDialog>
            <ConfirmPasswordDialog
                open={actionAwaitingPassword !== null}
                description="API keys grant long-lived access to your account. Confirm your password to continue."
                onOpenChange={(open) => {
                    if (!open) {
                        setActionAwaitingPassword(null);
                    }
                }}
                onConfirmed={() => {
                    const action = actionAwaitingPassword;

                    setActionAwaitingPassword(null);
                    action?.();
                }}
            />
        </AppLayout>
    );
}
