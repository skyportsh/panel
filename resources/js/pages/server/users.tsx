import { Head, router, useForm } from '@inertiajs/react';
import { Pencil, Plus, Trash2 } from 'lucide-react';
import { useState } from 'react';
import {
    destroy,
    store,
    update,
} from '@/actions/App/Http/Controllers/Client/ServerUsersController';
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
import { Checkbox } from '@/components/ui/checkbox';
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
import { Spinner } from '@/components/ui/spinner';
import { toast } from '@/components/ui/sonner';
import {
    Tooltip,
    TooltipContent,
    TooltipTrigger,
} from '@/components/ui/tooltip';
import AppLayout from '@/layouts/app-layout';
import { formatPermissionLabel } from '@/lib/server-permissions';
import { home } from '@/routes';
import { console as serverConsole } from '@/routes/client/servers';
import type { BreadcrumbItem } from '@/types';

type PermissionDefinition = {
    key: string;
    label: string;
    description: string;
};

type PermissionGroup = {
    id: string;
    label: string;
    description: string;
    permissions: PermissionDefinition[];
};

type SubuserEntry = {
    id: number;
    email: string;
    permissions: string[];
    created_at: string | null;
};

type Props = {
    server: {
        id: number;
        name: string;
        status: string;
        user_id: number;
    };
    subusers: SubuserEntry[];
    permissionGroups: PermissionGroup[];
    availablePermissions: string[];
    isOwner: boolean;
    canManage: boolean;
};

function PermissionCheckboxes({
    idPrefix,
    groups,
    available,
    selected,
    onChange,
}: {
    idPrefix: string;
    groups: PermissionGroup[];
    available: string[];
    selected: string[];
    onChange: (permissions: string[]) => void;
}) {
    const allSelected =
        available.length > 0 && available.every((p) => selected.includes(p));
    const someSelected =
        !allSelected && available.some((p) => selected.includes(p));

    const toggleAll = () => {
        onChange(allSelected ? [] : [...available]);
    };

    const toggleGroup = (group: PermissionGroup) => {
        const groupKeys = group.permissions.map((p) => p.key);
        const groupAllSelected = groupKeys.every((key) =>
            selected.includes(key),
        );

        if (groupAllSelected) {
            onChange(selected.filter((key) => !groupKeys.includes(key)));
        } else {
            onChange(Array.from(new Set([...selected, ...groupKeys])));
        }
    };

    const toggle = (permission: string) => {
        if (selected.includes(permission)) {
            onChange(selected.filter((p) => p !== permission));
        } else {
            onChange([...selected, permission]);
        }
    };

    return (
        <div className="space-y-4">
            <div className="flex items-center justify-between border-b border-border/50 pb-3">
                <div className="flex items-center gap-2">
                    <Checkbox
                        id={`${idPrefix}-select-all`}
                        checked={
                            allSelected
                                ? true
                                : someSelected
                                  ? 'indeterminate'
                                  : false
                        }
                        onCheckedChange={toggleAll}
                    />
                    <Label
                        htmlFor={`${idPrefix}-select-all`}
                        className="cursor-pointer text-sm font-medium"
                    >
                        Select all permissions
                    </Label>
                </div>
                <span className="text-xs text-muted-foreground">
                    {selected.length} / {available.length} selected
                </span>
            </div>

            <div className="relative max-h-80 space-y-4 overflow-y-auto pr-1">
                {groups.map((group) => {
                    const groupKeys = group.permissions.map((p) => p.key);
                    const groupAllSelected = groupKeys.every((key) =>
                        selected.includes(key),
                    );
                    const groupSomeSelected =
                        !groupAllSelected &&
                        groupKeys.some((key) => selected.includes(key));

                    return (
                        <div
                            key={group.id}
                            className="rounded-lg border border-border/60 bg-muted/20 p-3"
                        >
                            <div className="flex items-start justify-between gap-2 border-b border-border/40 pb-2">
                                <div className="flex items-start gap-2">
                                    <Checkbox
                                        id={`${idPrefix}-group-${group.id}`}
                                        checked={
                                            groupAllSelected
                                                ? true
                                                : groupSomeSelected
                                                  ? 'indeterminate'
                                                  : false
                                        }
                                        onCheckedChange={() =>
                                            toggleGroup(group)
                                        }
                                        className="mt-0.5"
                                    />
                                    <label
                                        htmlFor={`${idPrefix}-group-${group.id}`}
                                        className="cursor-pointer"
                                    >
                                        <p className="text-sm font-medium text-foreground">
                                            {group.label}
                                        </p>
                                        <p className="text-xs text-muted-foreground">
                                            {group.description}
                                        </p>
                                    </label>
                                </div>
                            </div>

                            <div className="mt-2.5 grid gap-2.5 pl-6">
                                {group.permissions.map((permission) => {
                                    const checkboxId = `${idPrefix}-perm-${permission.key}`;

                                    return (
                                        <div
                                            key={permission.key}
                                            className="flex items-start gap-2.5"
                                        >
                                            <Checkbox
                                                id={checkboxId}
                                                checked={selected.includes(
                                                    permission.key,
                                                )}
                                                onCheckedChange={() =>
                                                    toggle(permission.key)
                                                }
                                                className="mt-0.5"
                                            />
                                            <label
                                                htmlFor={checkboxId}
                                                className="cursor-pointer"
                                            >
                                                <p className="text-xs font-medium text-foreground">
                                                    {permission.label}
                                                </p>
                                                <p className="text-xs text-muted-foreground">
                                                    {permission.description}
                                                </p>
                                            </label>
                                        </div>
                                    );
                                })}
                            </div>
                        </div>
                    );
                })}
            </div>
        </div>
    );
}

function AddUserDialog({
    serverId,
    permissionGroups,
    availablePermissions,
}: {
    serverId: number;
    permissionGroups: PermissionGroup[];
    availablePermissions: string[];
}) {
    const [open, setOpen] = useState(false);
    const form = useForm({
        email: '',
        permissions: [] as string[],
    });

    const handleSubmit = (event: React.FormEvent<HTMLFormElement>) => {
        event.preventDefault();

        form.post(store.url(serverId), {
            preserveScroll: true,
            onSuccess: (page) => {
                const flashSuccess = (
                    page.props as { flash?: { success?: string | null } }
                ).flash?.success;
                form.reset();
                setOpen(false);
                toast.success(
                    flashSuccess ??
                        'Subuser permissions saved. If an account matches this email address, access has been granted.',
                );
            },
            onError: (errors) =>
                Object.values(errors).forEach((m) => toast.error(m)),
        });
    };

    return (
        <Dialog
            open={open}
            onOpenChange={(nextOpen) => {
                setOpen(nextOpen);
                if (!nextOpen) {
                    form.clearErrors();
                }
            }}
        >
            <DialogTrigger asChild>
                <Button size="sm">
                    <Plus className="h-4 w-4" />
                    Add subuser
                </Button>
            </DialogTrigger>
            <DialogContent className="sm:max-w-lg">
                <form onSubmit={handleSubmit}>
                    <DialogHeader>
                        <DialogTitle>Add subuser</DialogTitle>
                        <DialogDescription>
                            Grant access to this server by email address and
                            choose the exact permissions to assign.
                        </DialogDescription>
                    </DialogHeader>
                    <div className="mt-4 space-y-4">
                        <div className="grid gap-2">
                            <Label htmlFor="subuser-email">Email address</Label>
                            <Input
                                id="subuser-email"
                                type="email"
                                value={form.data.email}
                                onChange={(event) =>
                                    form.setData('email', event.target.value)
                                }
                                placeholder="user@example.com"
                                required
                            />
                            <InputError message={form.errors.email} />
                        </div>
                        <div className="grid gap-2">
                            <Label>Permissions</Label>
                            <PermissionCheckboxes
                                idPrefix="add-subuser"
                                groups={permissionGroups}
                                available={availablePermissions}
                                selected={form.data.permissions}
                                onChange={(permissions) =>
                                    form.setData('permissions', permissions)
                                }
                            />
                            <InputError message={form.errors.permissions} />
                        </div>
                    </div>
                    <DialogFooter className="mt-6">
                        <Button type="submit" disabled={form.processing}>
                            {form.processing && <Spinner />}
                            Save subuser
                        </Button>
                    </DialogFooter>
                </form>
            </DialogContent>
        </Dialog>
    );
}

function EditPermissionsDialog({
    subuser,
    serverId,
    permissionGroups,
    availablePermissions,
}: {
    subuser: SubuserEntry;
    serverId: number;
    permissionGroups: PermissionGroup[];
    availablePermissions: string[];
}) {
    const [open, setOpen] = useState(false);
    const form = useForm({
        permissions: [...subuser.permissions],
    });

    const handleSubmit = (event: React.FormEvent<HTMLFormElement>) => {
        event.preventDefault();

        form.patch(update.url({ server: serverId, serverUser: subuser.id }), {
            preserveScroll: true,
            onSuccess: () => {
                form.setDefaults();
                setOpen(false);
                toast.success('Permissions updated.');
            },
            onError: (errors) =>
                Object.values(errors).forEach((m) => toast.error(m)),
        });
    };

    return (
        <Dialog
            open={open}
            onOpenChange={(nextOpen) => {
                setOpen(nextOpen);
                if (nextOpen) {
                    form.setData('permissions', [...subuser.permissions]);
                    form.clearErrors();
                }
            }}
        >
            <Tooltip>
                <TooltipTrigger asChild>
                    <DialogTrigger asChild>
                        <Button
                            variant="ghost"
                            size="icon"
                            className="h-8 w-8 text-muted-foreground"
                            aria-label={`Edit permissions for ${subuser.email}`}
                        >
                            <Pencil className="h-3.5 w-3.5" />
                        </Button>
                    </DialogTrigger>
                </TooltipTrigger>
                <TooltipContent>Edit permissions</TooltipContent>
            </Tooltip>
            <DialogContent className="sm:max-w-lg">
                <form onSubmit={handleSubmit}>
                    <DialogHeader>
                        <DialogTitle>Edit subuser permissions</DialogTitle>
                        <DialogDescription>
                            Choose what {subuser.email} can do on this server.
                        </DialogDescription>
                    </DialogHeader>
                    <div className="mt-4">
                        <PermissionCheckboxes
                            idPrefix={`edit-subuser-${subuser.id}`}
                            groups={permissionGroups}
                            available={availablePermissions}
                            selected={form.data.permissions}
                            onChange={(permissions) =>
                                form.setData('permissions', permissions)
                            }
                        />
                        <InputError message={form.errors.permissions} />
                    </div>
                    <DialogFooter className="mt-6">
                        <Button
                            type="submit"
                            disabled={form.processing || !form.isDirty}
                        >
                            {form.processing && <Spinner />}
                            Save permissions
                        </Button>
                    </DialogFooter>
                </form>
            </DialogContent>
        </Dialog>
    );
}

function SubuserCard({
    subuser,
    serverId,
    permissionGroups,
    availablePermissions,
    canManage,
}: {
    subuser: SubuserEntry;
    serverId: number;
    permissionGroups: PermissionGroup[];
    availablePermissions: string[];
    canManage: boolean;
}) {
    const [deleting, setDeleting] = useState(false);

    const handleDelete = () => {
        setDeleting(true);
        router.delete(
            destroy.url({ server: serverId, serverUser: subuser.id }),
            {
                preserveScroll: true,
                onSuccess: () =>
                    toast.success('User removed from this server.'),
                onError: (errors) =>
                    Object.values(errors).forEach((m) => toast.error(m)),
                onFinish: () => setDeleting(false),
            },
        );
    };

    const initial = subuser.email.charAt(0).toUpperCase() || '?';
    const visiblePermissions = subuser.permissions.slice(0, 5);
    const remainingCount =
        subuser.permissions.length - visiblePermissions.length;

    return (
        <div className="group relative flex items-center gap-3 rounded-xl border border-border/70 bg-muted/20 px-1 py-1">
            <div className="relative flex h-14 w-14 shrink-0 items-center justify-center overflow-hidden rounded-lg bg-background text-muted-foreground shadow-xs ring-1 ring-border/60">
                <PlaceholderPattern
                    patternSize={4}
                    className="pointer-events-none absolute inset-0 size-full stroke-current opacity-[0.12]"
                />
                <span className="relative text-sm font-semibold">
                    {initial}
                </span>
            </div>
            <div className="min-w-0 flex-1 py-1.5 pl-2">
                <p className="truncate text-sm font-medium text-foreground">
                    {subuser.email}
                </p>
                <p className="text-xs text-muted-foreground">
                    {subuser.permissions.length} permission
                    {subuser.permissions.length === 1 ? '' : 's'} assigned
                </p>
                <div className="mt-1.5 flex flex-wrap gap-1">
                    {visiblePermissions.map((perm) => (
                        <span
                            key={perm}
                            className="rounded-full bg-muted px-2 py-0.5 text-[11px] font-medium text-muted-foreground"
                        >
                            {formatPermissionLabel(perm)}
                        </span>
                    ))}
                    {remainingCount > 0 ? (
                        <Tooltip>
                            <TooltipTrigger asChild>
                                <span className="cursor-default rounded-full bg-primary/10 px-2 py-0.5 text-[11px] font-medium text-primary">
                                    +{remainingCount} more
                                </span>
                            </TooltipTrigger>
                            <TooltipContent className="max-w-xs">
                                {subuser.permissions
                                    .slice(5)
                                    .map((perm) => formatPermissionLabel(perm))
                                    .join(', ')}
                            </TooltipContent>
                        </Tooltip>
                    ) : null}
                </div>
            </div>
            {canManage && (
                <div className="flex items-center gap-1 pr-2">
                    <EditPermissionsDialog
                        subuser={subuser}
                        serverId={serverId}
                        permissionGroups={permissionGroups}
                        availablePermissions={availablePermissions}
                    />
                    <AlertDialog>
                        <Tooltip>
                            <TooltipTrigger asChild>
                                <AlertDialogTrigger asChild>
                                    <Button
                                        variant="ghost"
                                        size="icon"
                                        className="h-8 w-8 text-muted-foreground hover:text-destructive"
                                        disabled={deleting}
                                        aria-label={`Remove ${subuser.email}`}
                                    >
                                        {deleting ? (
                                            <Spinner className="h-3.5 w-3.5" />
                                        ) : (
                                            <Trash2 className="h-3.5 w-3.5" />
                                        )}
                                    </Button>
                                </AlertDialogTrigger>
                            </TooltipTrigger>
                            <TooltipContent>Remove user</TooltipContent>
                        </Tooltip>
                        <AlertDialogContent>
                            <AlertDialogHeader>
                                <AlertDialogTitle>
                                    Remove {subuser.email}
                                </AlertDialogTitle>
                                <AlertDialogDescription>
                                    This will revoke all access for{' '}
                                    {subuser.email} on this server.
                                </AlertDialogDescription>
                            </AlertDialogHeader>
                            <AlertDialogFooter>
                                <AlertDialogCancel>Cancel</AlertDialogCancel>
                                <AlertDialogAction onClick={handleDelete}>
                                    Remove
                                </AlertDialogAction>
                            </AlertDialogFooter>
                        </AlertDialogContent>
                    </AlertDialog>
                </div>
            )}
        </div>
    );
}

export default function ServerUsers({
    server,
    subusers,
    permissionGroups,
    availablePermissions,
    isOwner,
    canManage,
}: Props) {
    const breadcrumbs: BreadcrumbItem[] = [
        { title: 'Home', href: home() },
        { title: server.name, href: serverConsole.url(server.id) },
        { title: 'Users', href: `/server/${server.id}/users` },
    ];

    return (
        <AppLayout breadcrumbs={breadcrumbs}>
            <Head title={`${server.name} — Users`} />

            <div className="px-4 py-6">
                <Heading
                    title="Users"
                    description="Manage who has access to this server and what they can do."
                />

                <div className="space-y-4">
                    <div className="rounded-md bg-sidebar p-1">
                        <div className="rounded-md border border-sidebar-accent bg-background p-6">
                            <div className="flex items-center justify-between gap-4">
                                <Heading
                                    variant="small"
                                    title="Subusers"
                                    description={
                                        isOwner
                                            ? 'Manage subuser access and granular permissions for this server.'
                                            : canManage
                                              ? "You're managing this server's users as an admin."
                                              : "You're viewing this server's subusers."
                                    }
                                />
                                {canManage && (
                                    <AddUserDialog
                                        serverId={server.id}
                                        permissionGroups={permissionGroups}
                                        availablePermissions={
                                            availablePermissions
                                        }
                                    />
                                )}
                            </div>

                            {subusers.length > 0 ? (
                                <div className="mt-4 grid gap-2 sm:grid-cols-2">
                                    {subusers.map((subuser) => (
                                        <SubuserCard
                                            key={subuser.id}
                                            subuser={subuser}
                                            serverId={server.id}
                                            permissionGroups={permissionGroups}
                                            availablePermissions={
                                                availablePermissions
                                            }
                                            canManage={canManage}
                                        />
                                    ))}
                                </div>
                            ) : (
                                <div className="mt-4 rounded-xl border border-dashed border-sidebar-border/70 px-4 py-6 text-center dark:border-sidebar-border">
                                    <p className="text-xs text-muted-foreground">
                                        No users have been added to this server
                                        yet.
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
