import { Form, Head, router } from '@inertiajs/react';
import {
    Crown,
    Ellipsis,
    Lock,
    LockOpen,
    Plus,
    Trash2,
    UserX,
    UserRoundCog,
} from 'lucide-react';
import { useRef, useState } from 'react';
import { toast } from '@/components/ui/sonner';
import {
    destroy,
    impersonate,
    index as adminUsers,
    show,
    store,
    suspend,
    unsuspend,
    bulkDestroy,
} from '@/routes/admin/users';
import { ConfirmDeleteDialog, DataTable } from '@/components/admin/data-table';
import type { Column, PaginatedData } from '@/components/admin/data-table';
import InputError from '@/components/input-error';
import { Avatar, AvatarFallback, AvatarImage } from '@/components/ui/avatar';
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
import { Input } from '@/components/ui/input';
import { Label } from '@/components/ui/label';
import { Spinner } from '@/components/ui/spinner';
import { Switch } from '@/components/ui/switch';
import {
    Tooltip,
    TooltipContent,
    TooltipTrigger,
} from '@/components/ui/tooltip';
import { useInitials } from '@/hooks/use-initials';
import { useDialogState } from '@/hooks/use-dialog-state';
import AdminLayout from '@/layouts/admin/layout';
import AppLayout from '@/layouts/app-layout';
import { formatDate, formatRelativeTime } from '@/lib/format';
import { cn } from '@/lib/utils';
import type { BreadcrumbItem, User } from '@/types';

// ─── Types ───────────────────────────────────────────────────────────────────

type AdminUser = User & {
    suspended_at: string | null;
    is_admin: boolean;
    two_factor_confirmed_at: string | null;
};

type Props = {
    users: PaginatedData<AdminUser>;
    filters: { search: string; admin_only: boolean };
};

const breadcrumbs: BreadcrumbItem[] = [
    { title: 'Admin', href: '/admin' },
    { title: 'Users', href: adminUsers.url() },
];

// ─── Create user modal ────────────────────────────────────────────────────────

function CreateUserModal({
    open,
    onClose,
}: {
    open: boolean;
    onClose: () => void;
}) {
    const MIN_MS = 600;
    const submitStart = useRef(0);
    const [submitting, setSubmitting] = useState(false);

    return (
        <Dialog
            open={open}
            onOpenChange={(open) => {
                if (!open) {
                    onClose();
                }
            }}
        >
            <DialogContent className="sm:max-w-md">
                <DialogHeader>
                    <DialogTitle>Create user</DialogTitle>
                </DialogHeader>

                <Form
                    {...store.form()}
                    options={{ preserveScroll: true }}
                    onStart={() => {
                        submitStart.current = Date.now();
                        setSubmitting(true);
                    }}
                    onFinish={() => {
                        const rem = MIN_MS - (Date.now() - submitStart.current);
                        setTimeout(
                            () => setSubmitting(false),
                            Math.max(0, rem),
                        );
                    }}
                    onSuccess={() => {
                        toast.success('User created');
                        onClose();
                    }}
                    onError={(errors) =>
                        Object.values(errors).forEach((m) => toast.error(m))
                    }
                    className="space-y-4"
                >
                    {({ errors }) => (
                        <>
                            <div className="grid gap-4">
                                <div className="grid gap-2">
                                    <Label htmlFor="create-name">Name</Label>
                                    <Input
                                        id="create-name"
                                        name="name"
                                        placeholder="John Doe"
                                        required
                                        autoFocus
                                    />
                                    <InputError message={errors.name} />
                                </div>
                                <div className="grid gap-2">
                                    <Label htmlFor="create-email">Email</Label>
                                    <Input
                                        id="create-email"
                                        name="email"
                                        type="email"
                                        placeholder="john@example.com"
                                        required
                                    />
                                    <InputError message={errors.email} />
                                </div>
                                <div className="grid gap-2">
                                    <Label htmlFor="create-password">
                                        Password
                                    </Label>
                                    <Input
                                        id="create-password"
                                        name="password"
                                        type="password"
                                        placeholder="Minimum 8 characters"
                                        required
                                    />
                                    <InputError message={errors.password} />
                                </div>
                                <div className="flex items-center justify-between">
                                    <div>
                                        <Label htmlFor="create-admin">
                                            Administrator
                                        </Label>
                                        <p className="text-xs text-muted-foreground">
                                            Grant full admin access
                                        </p>
                                    </div>
                                    <Switch
                                        id="create-admin"
                                        name="is_admin"
                                        value="1"
                                    />
                                </div>
                            </div>

                            <div className="flex justify-end">
                                <Button type="submit" disabled={submitting}>
                                    {submitting && <Spinner />}
                                    Create user
                                </Button>
                            </div>
                        </>
                    )}
                </Form>
            </DialogContent>
        </Dialog>
    );
}

// ─── Main page ────────────────────────────────────────────────────────────────

export default function Users({ users, filters }: Props) {
    const getInitials = useInitials();
    const creatingUserDialog = useDialogState<boolean>();
    const [search, setSearch] = useState(filters.search);
    const [adminOnly, setAdminOnly] = useState(filters.admin_only);
    const [deletingUser, setDeletingUser] = useState<AdminUser | null>(null);
    const [singleDeleting, setSingleDeleting] = useState(false);
    const [suspensionUser, setSuspensionUser] = useState<AdminUser | null>(
        null,
    );
    const [singleSuspending, setSingleSuspending] = useState(false);

    const navigate = (params: Record<string, string | boolean | undefined>) => {
        router.get(adminUsers.url(), params as Record<string, string>, {
            preserveState: true,
            replace: true,
        });
    };

    const handleSearch = (value: string) => {
        setSearch(value);
        navigate({ search: value, admin_only: adminOnly || undefined });
    };

    const toggleAdminOnly = () => {
        const next = !adminOnly;
        setAdminOnly(next);
        navigate({ search, admin_only: next || undefined });
    };

    const handleImpersonate = (user: AdminUser) => {
        router.post(
            impersonate.url(user.id),
            {},
            {
                onError: (errors) =>
                    Object.values(errors).forEach((message) =>
                        toast.error(message),
                    ),
            },
        );
    };

    const handleDeleteRequest = (user: AdminUser) => {
        setDeletingUser(user);
    };

    const handleSuspensionRequest = (user: AdminUser) => {
        setSuspensionUser(user);
    };

    const handleSuspension = (
        user: AdminUser,
        options?: {
            onFinish?: () => void;
            onSuccess?: () => void;
        },
    ) => {
        const action = user.suspended_at ? unsuspend : suspend;

        router.post(
            action.url(user.id),
            {},
            {
                onSuccess: () => {
                    toast.success(
                        user.suspended_at
                            ? 'User unsuspended'
                            : 'User suspended',
                    );
                    options?.onSuccess?.();
                },
                onFinish: () => options?.onFinish?.(),
                onError: (errors) =>
                    Object.values(errors).forEach((message) =>
                        toast.error(message),
                    ),
            },
        );
    };

    const columns: Column<AdminUser>[] = [
        {
            label: 'User',
            width: 'w-[45%]',
            render: (user) => (
                <div className="flex items-center gap-3">
                    <div className="flex size-9 shrink-0 items-center justify-center rounded-md border border-black/5 bg-muted/30 p-0.5 dark:border-white/5">
                        <Avatar className="size-full overflow-hidden rounded-[7px] border-0">
                            <AvatarImage
                                src={user.avatar}
                                alt={user.name}
                                className="object-cover"
                            />
                            <AvatarFallback className="rounded-[7px] bg-muted text-xs text-muted-foreground">
                                {getInitials(user.name)}
                            </AvatarFallback>
                        </Avatar>
                    </div>
                    <div className="min-w-0">
                        <div className="flex items-center gap-1.5">
                            <p className="truncate text-sm font-medium text-foreground">
                                {user.name}
                            </p>
                            {user.is_admin && (
                                <Tooltip>
                                    <TooltipTrigger asChild>
                                        <button
                                            type="button"
                                            onClick={(e) => {
                                                e.stopPropagation();
                                                toggleAdminOnly();
                                            }}
                                            className="-m-1.5 cursor-pointer rounded-md p-1.5 transition-transform duration-150 ease-out hover:bg-yellow-500/10 active:scale-90 active:duration-0"
                                        >
                                            <Crown
                                                className={cn(
                                                    'h-3.5 w-3.5 shrink-0 text-yellow-500',
                                                    adminOnly && 'fill-current',
                                                )}
                                            />
                                        </button>
                                    </TooltipTrigger>
                                    <TooltipContent>
                                        {adminOnly
                                            ? 'Show all users'
                                            : 'Filter admins'}
                                    </TooltipContent>
                                </Tooltip>
                            )}
                        </div>
                        <p className="truncate text-xs text-muted-foreground">
                            {user.email}
                        </p>
                    </div>
                </div>
            ),
        },
        {
            label: 'Last updated',
            width: 'w-[20%]',
            render: (user) => (
                <div className="text-xs text-muted-foreground">
                    <Tooltip>
                        <TooltipTrigger asChild>
                            <span className="cursor-default">
                                {formatRelativeTime(user.updated_at)}
                            </span>
                        </TooltipTrigger>
                        <TooltipContent>
                            {formatDate(user.updated_at, true)}
                        </TooltipContent>
                    </Tooltip>
                </div>
            ),
        },
        {
            label: '2FA',
            width: 'flex-1',
            render: (user) => (
                <div className="flex items-center">
                    {user.two_factor_confirmed_at ? (
                        <Tooltip>
                            <TooltipTrigger asChild>
                                <Lock className="h-3.5 w-3.5 text-emerald-500" />
                            </TooltipTrigger>
                            <TooltipContent>2FA enabled</TooltipContent>
                        </Tooltip>
                    ) : (
                        <Tooltip>
                            <TooltipTrigger asChild>
                                <LockOpen className="h-3.5 w-3.5 text-muted-foreground/50" />
                            </TooltipTrigger>
                            <TooltipContent>2FA disabled</TooltipContent>
                        </Tooltip>
                    )}
                </div>
            ),
        },
    ];

    const rowMenu = (user: AdminUser) => {
        return (
            <DropdownMenu modal={false}>
                <DropdownMenuTrigger asChild>
                    <button
                        type="button"
                        className="flex h-7 w-7 cursor-pointer items-center justify-center rounded-md text-muted-foreground opacity-0 transition-all duration-150 ease-out hover:bg-muted hover:text-foreground group-hover:opacity-100 data-[state=open]:opacity-100"
                    >
                        <Ellipsis className="h-4 w-4" />
                    </button>
                </DropdownMenuTrigger>
                <DropdownMenuContent align="end" className="w-48">
                    <DropdownMenuItem
                        className="cursor-pointer"
                        onSelect={(event) => {
                            event.preventDefault();
                            handleSuspensionRequest(user);
                        }}
                    >
                        <UserX className="mr-2 h-4 w-4" />
                        {user.suspended_at ? 'Unsuspend' : 'Suspend'}
                    </DropdownMenuItem>
                    <DropdownMenuItem
                        className="cursor-pointer"
                        disabled={user.is_admin || Boolean(user.suspended_at)}
                        onSelect={(event) => {
                            event.preventDefault();
                            handleImpersonate(user);
                        }}
                    >
                        <UserRoundCog className="mr-2 h-4 w-4" />
                        Impersonate
                    </DropdownMenuItem>
                    <DropdownMenuItem
                        className="cursor-pointer"
                        onSelect={(event) => {
                            event.preventDefault();
                            handleDeleteRequest(user);
                        }}
                    >
                        <Trash2 className="mr-2 h-4 w-4" />
                        Delete
                    </DropdownMenuItem>
                </DropdownMenuContent>
            </DropdownMenu>
        );
    };

    return (
        <AppLayout breadcrumbs={breadcrumbs}>
            <Head title="Admin — Users" />

            <AdminLayout
                title="Users"
                description="Manage user accounts across the system."
            >
                <DataTable
                    data={users}
                    columns={columns}
                    searchValue={search}
                    onSearch={handleSearch}
                    onRowClick={(user) => router.visit(show.url(user.id))}
                    rowMenu={rowMenu}
                    bulkDeleteUrl={bulkDestroy.url()}
                    entityName="user"
                    emptyMessage="No users found"
                    actions={
                        <Button
                            size="table"
                            onClick={() => creatingUserDialog.show(true)}
                        >
                            <Plus className="h-3.5 w-3.5" />
                            Create new
                        </Button>
                    }
                />
            </AdminLayout>

            {creatingUserDialog.payload && (
                <CreateUserModal
                    open={creatingUserDialog.open}
                    onClose={creatingUserDialog.hide}
                />
            )}

            <ConfirmDeleteDialog
                open={suspensionUser !== null}
                onOpenChange={(open) => {
                    if (!open) {
                        setSuspensionUser(null);
                    }
                }}
                title={`${suspensionUser?.suspended_at ? 'Unsuspend' : 'Suspend'} ${suspensionUser?.name}?`}
                description={
                    suspensionUser?.suspended_at
                        ? 'This will restore this account and allow the user to sign in again.'
                        : 'This will immediately block this account from signing in until it is unsuspended.'
                }
                loading={singleSuspending}
                confirmLabel={
                    suspensionUser?.suspended_at ? 'Unsuspend' : 'Suspend'
                }
                onConfirm={() => {
                    if (!suspensionUser) {
                        return;
                    }

                    setSingleSuspending(true);
                    handleSuspension(suspensionUser, {
                        onSuccess: () => setSuspensionUser(null),
                        onFinish: () => setSingleSuspending(false),
                    });
                }}
            />

            <ConfirmDeleteDialog
                open={deletingUser !== null}
                onOpenChange={(open) => {
                    if (!open) {
                        setDeletingUser(null);
                    }
                }}
                title={`Delete ${deletingUser?.name}?`}
                description="This action cannot be undone. This account will be permanently removed."
                loading={singleDeleting}
                onConfirm={() => {
                    if (!deletingUser) {
                        return;
                    }
                    setSingleDeleting(true);
                    router.delete(destroy.url(deletingUser.id), {
                        onSuccess: () => {
                            toast.success(`${deletingUser.name} deleted`);
                            setDeletingUser(null);
                        },
                        onFinish: () => setSingleDeleting(false),
                    });
                }}
            />
        </AppLayout>
    );
}
