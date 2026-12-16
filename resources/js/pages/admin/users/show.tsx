import { Form, Link, router } from '@inertiajs/react';
import { Crown, ShieldCheck, ShieldOff } from 'lucide-react';
import { useState } from 'react';
import {
    ActionRow,
    DetailList,
    RecordPage,
    RecordSection,
} from '@/components/admin/record-page';
import { ConfirmDeleteDialog } from '@/components/admin/data-table';
import InputError from '@/components/input-error';
import { Avatar, AvatarFallback, AvatarImage } from '@/components/ui/avatar';
import { Button } from '@/components/ui/button';
import { Input } from '@/components/ui/input';
import { Label } from '@/components/ui/label';
import { toast } from '@/components/ui/sonner';
import { Spinner } from '@/components/ui/spinner';
import { Switch } from '@/components/ui/switch';
import { useInitials } from '@/hooks/use-initials';
import { formatDate, formatRelativeTime } from '@/lib/format';
import { cn } from '@/lib/utils';
import {
    destroy,
    impersonate,
    index as adminUsers,
    resetTwoFactor,
    show,
    suspend,
    unsuspend,
    update,
    updatePassword,
    updateRole,
} from '@/routes/admin/users';
import type { User } from '@/types';

type AdminUser = User & {
    is_admin: boolean;
    suspended_at: string | null;
    two_factor_confirmed_at: string | null;
    two_factor_enabled: boolean;
    credentials_protected: boolean;
};

type OwnedServer = {
    id: number;
    name: string;
    status: string;
    memory_mib: number;
    disk_mib: number;
    cpu_limit: number;
    node: string | null;
};

type Props = {
    user: AdminUser;
    servers: OwnedServer[];
    tab: string;
};

const TABS = [
    { id: 'overview', label: 'Overview' },
    { id: 'settings', label: 'Settings' },
    { id: 'servers', label: 'Servers' },
    { id: 'danger', label: 'Danger' },
];

type Confirming = 'suspend' | 'delete' | 'two-factor' | null;

function showErrors(errors: Record<string, string>) {
    Object.values(errors).forEach((message) => toast.error(message));
}

function mib(value: number): string {
    if (value === 0) {
        return 'Unlimited';
    }

    return value >= 1024
        ? `${(value / 1024).toLocaleString(undefined, { maximumFractionDigits: 1 })} GiB`
        : `${value} MiB`;
}

function StatusPill({ suspended }: { suspended: boolean }) {
    return (
        <span
            className={cn(
                'rounded-full px-2 py-0.5 text-xs font-medium',
                suspended
                    ? 'bg-destructive/10 text-destructive'
                    : 'bg-emerald-500/10 text-emerald-700 dark:text-emerald-400',
            )}
        >
            {suspended ? 'Suspended' : 'Active'}
        </span>
    );
}

export default function ShowUser({ user, servers, tab }: Props) {
    const getInitials = useInitials();
    const isSuspended = user.suspended_at !== null;
    const [confirming, setConfirming] = useState<Confirming>(null);
    const [working, setWorking] = useState(false);

    const post = (
        method: 'post' | 'delete',
        url: string,
        onSuccess?: () => void,
    ) => {
        setWorking(true);
        router.visit(url, {
            method,
            preserveScroll: true,
            onSuccess: () => {
                setConfirming(null);
                onSuccess?.();
            },
            onError: showErrors,
            onFinish: () => setWorking(false),
        });
    };

    return (
        <RecordPage
            title={user.name}
            subtitle={user.email}
            back={{ href: adminUsers.url(), label: 'Users' }}
            breadcrumbs={[
                { title: 'Admin', href: '/admin' },
                { title: 'Users', href: adminUsers.url() },
                { title: user.name, href: show.url(user.id) },
            ]}
            leading={
                <Avatar className="size-12 shrink-0 overflow-hidden rounded-lg">
                    <AvatarImage src={user.avatar} alt={user.name} />
                    <AvatarFallback className="rounded-lg bg-muted text-base text-muted-foreground">
                        {getInitials(user.name)}
                    </AvatarFallback>
                </Avatar>
            }
            badges={
                <>
                    <StatusPill suspended={isSuspended} />
                    {user.is_admin && (
                        <span className="inline-flex items-center gap-1 rounded-full bg-amber-500/10 px-2 py-0.5 text-xs font-medium text-amber-700 dark:text-amber-400">
                            <Crown className="size-3" />
                            Administrator
                        </span>
                    )}
                </>
            }
            actions={
                !user.is_admin &&
                !isSuspended && (
                    <Form {...impersonate.form(user.id)} onError={showErrors}>
                        {({ processing }) => (
                            <Button
                                type="submit"
                                variant="outline"
                                size="sm"
                                disabled={processing}
                            >
                                {processing && <Spinner />}
                                Impersonate
                            </Button>
                        )}
                    </Form>
                )
            }
            tabs={TABS}
            tab={tab}
            overlays={
                <>
                    <ConfirmDeleteDialog
                        open={confirming === 'suspend'}
                        onOpenChange={(open) => !open && setConfirming(null)}
                        title={`${isSuspended ? 'Unsuspend' : 'Suspend'} ${user.name}?`}
                        description={
                            isSuspended
                                ? 'This restores the account and lets the user sign in again.'
                                : 'This immediately blocks the account from signing in until it is unsuspended.'
                        }
                        confirmLabel={isSuspended ? 'Unsuspend' : 'Suspend'}
                        loading={working}
                        onConfirm={() =>
                            post(
                                'post',
                                (isSuspended ? unsuspend : suspend).url(
                                    user.id,
                                ),
                            )
                        }
                    />
                    <ConfirmDeleteDialog
                        open={confirming === 'two-factor'}
                        onOpenChange={(open) => !open && setConfirming(null)}
                        title={`Reset two-factor for ${user.name}?`}
                        description="This turns two-factor authentication off and signs the user out. They can set it up again from their account settings."
                        confirmLabel="Reset"
                        loading={working}
                        onConfirm={() =>
                            post('delete', resetTwoFactor.url(user.id))
                        }
                    />
                    <ConfirmDeleteDialog
                        open={confirming === 'delete'}
                        onOpenChange={(open) => !open && setConfirming(null)}
                        title={`Delete ${user.name}?`}
                        description="This can't be undone. The account and every server it owns are permanently removed."
                        loading={working}
                        onConfirm={() => post('delete', destroy.url(user.id))}
                    />
                </>
            }
        >
            {(active) => (
                <>
                    {active === 'overview' && (
                        <div className="grid gap-4 lg:grid-cols-3">
                            <RecordSection
                                title="Account"
                                className="lg:col-span-2"
                            >
                                <DetailList
                                    items={[
                                        {
                                            label: 'User ID',
                                            value: `#${user.id}`,
                                        },
                                        { label: 'Name', value: user.name },
                                        { label: 'Email', value: user.email },
                                        {
                                            label: 'Email verified',
                                            value: user.email_verified_at
                                                ? formatDate(
                                                      user.email_verified_at,
                                                      true,
                                                  )
                                                : 'Not verified',
                                        },
                                        {
                                            label: 'Role',
                                            value: user.is_admin
                                                ? 'Administrator'
                                                : 'User',
                                        },
                                        {
                                            label: 'Joined',
                                            value: formatDate(
                                                user.created_at,
                                                true,
                                            ),
                                        },
                                        {
                                            label: 'Last updated',
                                            value: formatRelativeTime(
                                                user.updated_at,
                                            ),
                                        },
                                    ]}
                                />
                            </RecordSection>
                            <div className="space-y-4">
                                <RecordSection title="Servers owned">
                                    <p className="text-3xl font-semibold text-foreground">
                                        {servers.length}
                                    </p>
                                </RecordSection>
                                <RecordSection title="Two-factor">
                                    <p
                                        className={cn(
                                            'flex items-center gap-2 text-sm font-medium',
                                            user.two_factor_enabled
                                                ? 'text-emerald-700 dark:text-emerald-400'
                                                : 'text-muted-foreground',
                                        )}
                                    >
                                        {user.two_factor_enabled ? (
                                            <ShieldCheck className="size-4" />
                                        ) : (
                                            <ShieldOff className="size-4" />
                                        )}
                                        {user.two_factor_enabled
                                            ? `Enabled ${formatDate(user.two_factor_confirmed_at)}`
                                            : 'Not enabled'}
                                    </p>
                                </RecordSection>
                            </div>
                        </div>
                    )}

                    {active === 'settings' && (
                        <div className="grid gap-4 lg:grid-cols-2">
                            <RecordSection
                                title="Profile"
                                description="The user's name and email address. Changing the email unverifies it and signs the user out."
                            >
                                <Form
                                    {...update.form(user.id)}
                                    options={{ preserveScroll: true }}
                                    onSuccess={() =>
                                        toast.success('Profile updated')
                                    }
                                    className="space-y-4"
                                >
                                    {({ errors, processing }) => (
                                        <>
                                            <div className="grid gap-2">
                                                <Label htmlFor="name">
                                                    Name
                                                </Label>
                                                <Input
                                                    id="name"
                                                    name="name"
                                                    defaultValue={user.name}
                                                    required
                                                />
                                                <InputError
                                                    message={errors.name}
                                                />
                                            </div>
                                            <div className="grid gap-2">
                                                <Label htmlFor="email">
                                                    Email
                                                </Label>
                                                <Input
                                                    id="email"
                                                    name="email"
                                                    type="email"
                                                    defaultValue={user.email}
                                                    disabled={
                                                        user.credentials_protected
                                                    }
                                                    required
                                                />
                                                {user.credentials_protected && (
                                                    <input
                                                        type="hidden"
                                                        name="email"
                                                        value={user.email}
                                                    />
                                                )}
                                                <InputError
                                                    message={errors.email}
                                                />
                                                {user.credentials_protected && (
                                                    <p className="text-xs text-muted-foreground">
                                                        {user.is_admin
                                                            ? 'Administrators change their own email from their profile.'
                                                            : 'Former administrators change their own email from their profile.'}
                                                    </p>
                                                )}
                                            </div>
                                            <div className="flex justify-end">
                                                <Button
                                                    type="submit"
                                                    disabled={processing}
                                                >
                                                    {processing && <Spinner />}
                                                    Save profile
                                                </Button>
                                            </div>
                                        </>
                                    )}
                                </Form>
                            </RecordSection>

                            <RecordSection
                                title="Password"
                                description={
                                    user.credentials_protected
                                        ? 'Only this user can change their password.'
                                        : 'Set a new password. The user is signed out of every device and their passkeys are removed.'
                                }
                            >
                                {user.credentials_protected ? (
                                    <p className="text-sm text-muted-foreground">
                                        {user.is_admin
                                            ? 'Administrators'
                                            : 'Former administrators'}{' '}
                                        change it from their profile.
                                    </p>
                                ) : (
                                    <Form
                                        {...updatePassword.form(user.id)}
                                        options={{ preserveScroll: true }}
                                        resetOnSuccess
                                        onSuccess={() =>
                                            toast.success('Password updated')
                                        }
                                        className="space-y-4"
                                    >
                                        {({ errors, processing }) => (
                                            <>
                                                <div className="grid gap-2">
                                                    <Label htmlFor="password">
                                                        New password
                                                    </Label>
                                                    <Input
                                                        id="password"
                                                        name="password"
                                                        type="password"
                                                        autoComplete="new-password"
                                                        required
                                                    />
                                                    <InputError
                                                        message={
                                                            errors.password
                                                        }
                                                    />
                                                </div>
                                                <div className="grid gap-2">
                                                    <Label htmlFor="password_confirmation">
                                                        Confirm password
                                                    </Label>
                                                    <Input
                                                        id="password_confirmation"
                                                        name="password_confirmation"
                                                        type="password"
                                                        autoComplete="new-password"
                                                        required
                                                    />
                                                </div>
                                                <div className="flex justify-end">
                                                    <Button
                                                        type="submit"
                                                        disabled={processing}
                                                    >
                                                        {processing && (
                                                            <Spinner />
                                                        )}
                                                        Set password
                                                    </Button>
                                                </div>
                                            </>
                                        )}
                                    </Form>
                                )}
                            </RecordSection>

                            <RecordSection title="Access">
                                <div className="divide-y divide-border/60">
                                    <ActionRow
                                        title="Administrator"
                                        description="Full access to the admin area. You can't change your own role."
                                    >
                                        <Switch
                                            checked={user.is_admin}
                                            disabled={working}
                                            onCheckedChange={(checked) => {
                                                setWorking(true);
                                                router.put(
                                                    updateRole.url(user.id),
                                                    { is_admin: checked },
                                                    {
                                                        preserveScroll: true,
                                                        onError: showErrors,
                                                        onFinish: () =>
                                                            setWorking(false),
                                                    },
                                                );
                                            }}
                                        />
                                    </ActionRow>
                                    <ActionRow
                                        title="Two-factor authentication"
                                        description={
                                            user.two_factor_enabled
                                                ? 'Turn it off for a user who lost their authenticator.'
                                                : 'The user has not turned it on.'
                                        }
                                    >
                                        <Button
                                            variant="outline"
                                            size="sm"
                                            disabled={!user.two_factor_enabled}
                                            onClick={() =>
                                                setConfirming('two-factor')
                                            }
                                        >
                                            Reset
                                        </Button>
                                    </ActionRow>
                                </div>
                            </RecordSection>
                        </div>
                    )}

                    {active === 'servers' && (
                        <RecordSection title={`Servers (${servers.length})`}>
                            {servers.length === 0 ? (
                                <p className="text-sm text-muted-foreground">
                                    This user doesn't own any servers.
                                </p>
                            ) : (
                                <table className="w-full text-sm">
                                    <thead>
                                        <tr className="text-left text-xs text-muted-foreground">
                                            <th className="pb-2 font-medium">
                                                Name
                                            </th>
                                            <th className="pb-2 font-medium">
                                                Node
                                            </th>
                                            <th className="pb-2 font-medium">
                                                Memory
                                            </th>
                                            <th className="pb-2 font-medium">
                                                Disk
                                            </th>
                                            <th className="pb-2 font-medium">
                                                Status
                                            </th>
                                        </tr>
                                    </thead>
                                    <tbody className="divide-y divide-border/60">
                                        {servers.map((server) => (
                                            <tr
                                                key={server.id}
                                                onClick={() =>
                                                    router.visit(
                                                        `/admin/servers/${server.id}`,
                                                    )
                                                }
                                                className="cursor-pointer transition-colors hover:bg-muted/40"
                                            >
                                                <td className="py-2.5 font-medium text-foreground">
                                                    <Link
                                                        href={`/admin/servers/${server.id}`}
                                                        onClick={(e) =>
                                                            e.stopPropagation()
                                                        }
                                                        className="hover:underline"
                                                    >
                                                        {server.name}
                                                    </Link>
                                                </td>
                                                <td className="py-2.5 text-muted-foreground">
                                                    {server.node ?? '—'}
                                                </td>
                                                <td className="py-2.5 text-muted-foreground">
                                                    {mib(server.memory_mib)}
                                                </td>
                                                <td className="py-2.5 text-muted-foreground">
                                                    {mib(server.disk_mib)}
                                                </td>
                                                <td className="py-2.5 text-muted-foreground capitalize">
                                                    {server.status.replace(
                                                        '_',
                                                        ' ',
                                                    )}
                                                </td>
                                            </tr>
                                        ))}
                                    </tbody>
                                </table>
                            )}
                        </RecordSection>
                    )}

                    {active === 'danger' && (
                        <RecordSection title="Danger zone">
                            <div className="divide-y divide-border/60">
                                <ActionRow
                                    title={
                                        isSuspended
                                            ? 'Unsuspend account'
                                            : 'Suspend account'
                                    }
                                    description={
                                        isSuspended
                                            ? 'Let this user sign in again.'
                                            : 'Block this user from signing in until unsuspended.'
                                    }
                                >
                                    <Button
                                        variant={
                                            isSuspended
                                                ? 'outline'
                                                : 'destructive'
                                        }
                                        size="sm"
                                        onClick={() => setConfirming('suspend')}
                                    >
                                        {isSuspended ? 'Unsuspend' : 'Suspend'}
                                    </Button>
                                </ActionRow>
                                <ActionRow
                                    title="Delete account"
                                    description={`Permanently remove this account${servers.length > 0 ? ` and its ${servers.length} server${servers.length === 1 ? '' : 's'}` : ''}.`}
                                >
                                    <Button
                                        variant="destructive"
                                        size="sm"
                                        onClick={() => setConfirming('delete')}
                                    >
                                        Delete
                                    </Button>
                                </ActionRow>
                            </div>
                        </RecordSection>
                    )}
                </>
            )}
        </RecordPage>
    );
}
