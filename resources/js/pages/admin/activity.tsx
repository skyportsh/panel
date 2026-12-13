import { Head, router } from '@inertiajs/react';
import { useState } from 'react';
import { DataTable } from '@/components/admin/data-table';
import type { Column, PaginatedData } from '@/components/admin/data-table';
import {
    Dialog,
    DialogContent,
    DialogDescription,
    DialogHeader,
    DialogTitle,
} from '@/components/ui/dialog';
import {
    Select,
    SelectContent,
    SelectItem,
    SelectTrigger,
    SelectValue,
} from '@/components/ui/select';
import AdminLayout from '@/layouts/admin/layout';
import AppLayout from '@/layouts/app-layout';
import { formatPermissionLabel } from '@/lib/server-permissions';
import { cn } from '@/lib/utils';
import { index as adminActivity } from '@/routes/admin/activity';
import type { BreadcrumbItem } from '@/types';

type ActivityUser = {
    id: number;
    name: string;
    email: string;
};

type ActivityContext = {
    full_url?: string;
    query?: Record<string, string>;
    referer?: string | null;
    route_parameters?: Record<string, string | number | boolean>;
    impersonator_id?: number;
    server_id?: number;
    server_name?: string;
    server_user_id?: number | null;
    target_email?: string;
    permissions?: string[];
    previous_permissions?: string[];
    removed_permissions?: string[];
    revoked_subusers_count?: number;
    signal?: string;
    outcome?: string;
    admin_audit?: {
        target_user_id?: number | null;
        account_matched?: boolean;
    };
};

type ActivityItem = {
    action: string;
    context: ActivityContext;
    createdAt: string | null;
    createdAtHuman: string | null;
    id: number;
    method: string;
    path: string;
    routeName: string | null;
    statusCode: number | null;
    user: ActivityUser | null;
    userAgent: string | null;
};

type Props = {
    activities: PaginatedData<ActivityItem>;
    filters: { search: string; type?: string };
};

const breadcrumbs: BreadcrumbItem[] = [
    {
        title: 'Admin',
        href: '/admin',
    },
    {
        title: 'Activity',
        href: adminActivity.url(),
    },
];

function methodColor(method: string): string {
    switch (method.toUpperCase()) {
        case 'GET':
            return 'text-emerald-500';
        case 'POST':
            return 'text-sky-500';
        case 'PATCH':
        case 'PUT':
            return 'text-amber-500';
        case 'DELETE':
            return 'text-red-500';
        default:
            return 'text-muted-foreground';
    }
}

function statusColor(code: number | null): string {
    if (!code) {
        return 'text-muted-foreground';
    }

    if (code < 300) {
        return 'text-emerald-500';
    }

    if (code < 400) {
        return 'text-sky-500';
    }

    if (code < 500) {
        return 'text-amber-500';
    }

    return 'text-red-500';
}

function deviceLabel(userAgent: string | null): string {
    const agent = userAgent?.toLowerCase() ?? '';

    if (
        agent.includes('iphone') ||
        agent.includes('android') ||
        agent.includes('mobile')
    ) {
        return 'Mobile device';
    }

    if (agent.includes('ipad') || agent.includes('tablet')) {
        return 'Tablet';
    }

    return 'Desktop browser';
}

function formatActivityOutcome(outcome: string): string {
    switch (outcome) {
        case 'created':
            return 'Created';
        case 'updated':
            return 'Updated';
        case 'removed':
            return 'Removed';
        case 'self_rejected':
            return 'Rejected (own email)';
        case 'owner_rejected':
            return 'Rejected (server owner)';
        case 'duplicate_rejected':
            return 'Rejected (already assigned)';
        default:
            return outcome;
    }
}

function activitySubtitle(item: ActivityItem): string {
    const ctx = item.context;

    if (ctx?.target_email && ctx?.server_name) {
        const suffix =
            ctx.outcome &&
            ctx.outcome !== 'created' &&
            ctx.outcome !== 'updated' &&
            ctx.outcome !== 'removed'
                ? ` · ${formatActivityOutcome(ctx.outcome)}`
                : '';

        return `${ctx.server_name} · ${ctx.target_email}${suffix}`;
    }

    if (ctx?.server_name && ctx?.signal) {
        return `${ctx.server_name} · ${ctx.signal}`;
    }

    return item.path;
}

function DetailRow({ label, value }: { label: string; value: string | null }) {
    if (!value) {
        return null;
    }

    return (
        <div className="grid gap-1">
            <p className="text-xs text-muted-foreground">{label}</p>
            <p className="wrap-break-word text-sm text-foreground">{value}</p>
        </div>
    );
}

function PermissionPillRow({
    label,
    permissions,
}: {
    label: string;
    permissions?: string[];
}) {
    if (!permissions || permissions.length === 0) {
        return null;
    }

    return (
        <div className="grid gap-1.5">
            <p className="text-xs text-muted-foreground">{label}</p>
            <div className="flex flex-wrap gap-1">
                {permissions.map((perm) => (
                    <span
                        key={perm}
                        className="rounded-full bg-muted px-2 py-0.5 text-[11px] font-medium text-muted-foreground"
                    >
                        {formatPermissionLabel(perm)}
                    </span>
                ))}
            </div>
        </div>
    );
}

const columns: Column<ActivityItem>[] = [
    {
        label: 'User',
        width: 'hidden sm:block sm:w-[22%] sm:min-w-0 sm:shrink-0 sm:pr-4',
        render: (item) => (
            <>
                <p className="truncate text-sm font-medium text-foreground">
                    {item.user?.name ?? 'System'}
                </p>
                <p className="mt-0.5 truncate text-xs text-muted-foreground">
                    {item.user?.email ?? '—'}
                </p>
            </>
        ),
    },
    {
        label: 'Activity',
        width: 'min-w-0 flex-1 pr-3 sm:w-[30%] sm:flex-none sm:shrink-0 sm:pr-4',
        render: (item) => (
            <>
                <p className="truncate text-sm font-medium text-foreground">
                    {item.action}
                </p>
                <p className="mt-0.5 truncate text-xs text-muted-foreground">
                    {activitySubtitle(item)}
                </p>
                <p className="mt-0.5 truncate text-xs text-muted-foreground/80 sm:hidden">
                    {item.user?.name ?? 'System'}
                </p>
            </>
        ),
    },
    {
        label: 'Method',
        width: 'w-16 shrink-0 pr-2 sm:w-[11%] sm:min-w-[4.5rem] sm:pr-3',
        render: (item) => (
            <span
                className={cn(
                    'block whitespace-nowrap font-mono text-xs font-medium',
                    methodColor(item.method),
                )}
            >
                {item.method}
            </span>
        ),
    },
    {
        label: 'Status',
        width: 'w-10 shrink-0 pr-2 sm:w-[9%] sm:min-w-[3rem] sm:pr-3',
        render: (item) => (
            <span
                className={cn(
                    'block whitespace-nowrap font-mono text-xs font-medium',
                    statusColor(item.statusCode),
                )}
            >
                {item.statusCode ?? '—'}
            </span>
        ),
    },
    {
        label: 'Time',
        width: 'w-20 shrink-0 text-right sm:min-w-0 sm:w-auto sm:flex-1 sm:text-left',
        render: (item) => (
            <p className="text-xs text-muted-foreground sm:truncate sm:text-sm">
                {item.createdAtHuman ?? 'Unknown'}
            </p>
        ),
    },
];

export default function Activity({ activities, filters }: Props) {
    const [search, setSearch] = useState(filters.search);
    const [typeFilter, setTypeFilter] = useState(filters.type || 'all');
    const [selectedActivity, setSelectedActivity] =
        useState<ActivityItem | null>(null);

    const navigate = (nextSearch: string, nextType: string) => {
        router.get(
            adminActivity.url(),
            {
                search: nextSearch || undefined,
                type: nextType && nextType !== 'all' ? nextType : undefined,
            },
            { preserveState: true, replace: true },
        );
    };

    const handleSearch = (value: string) => {
        setSearch(value);
        navigate(value, typeFilter);
    };

    const handleTypeChange = (value: string) => {
        setTypeFilter(value);
        navigate(search, value);
    };

    return (
        <AppLayout breadcrumbs={breadcrumbs}>
            <Head title="Admin — Activity" />

            <AdminLayout
                title="Activity"
                description="A log of all activity across the panel."
            >
                <DataTable
                    data={activities}
                    columns={columns}
                    searchValue={search}
                    onSearch={handleSearch}
                    onRowClick={setSelectedActivity}
                    selectable={false}
                    emptyMessage="No activity found"
                    emptySearchMessage="Try a different search term or filter."
                    entityName="activity"
                    actions={
                        <Select
                            value={typeFilter}
                            onValueChange={handleTypeChange}
                        >
                            <SelectTrigger className="h-7 w-32 text-xs">
                                <SelectValue placeholder="All types" />
                            </SelectTrigger>
                            <SelectContent>
                                <SelectItem value="all">All types</SelectItem>
                                <SelectItem value="subusers">
                                    Subusers
                                </SelectItem>
                                <SelectItem value="server">Server</SelectItem>
                                <SelectItem value="admin">Admin</SelectItem>
                                <SelectItem value="auth">Auth</SelectItem>
                                <SelectItem value="account">Account</SelectItem>
                            </SelectContent>
                        </Select>
                    }
                />

                <Dialog
                    open={selectedActivity !== null}
                    onOpenChange={(open) => {
                        if (!open) {
                            setSelectedActivity(null);
                        }
                    }}
                >
                    <DialogContent className="max-h-[85vh] max-w-lg overflow-y-auto rounded-xl border-border/80">
                        {selectedActivity ? (
                            <>
                                <DialogHeader className="text-left">
                                    <DialogTitle>
                                        {selectedActivity.action}
                                    </DialogTitle>
                                    <DialogDescription>
                                        Activity details
                                    </DialogDescription>
                                </DialogHeader>

                                <div className="space-y-4">
                                    <DetailRow
                                        label="Actor"
                                        value={
                                            selectedActivity.user
                                                ? `${selectedActivity.user.name} (${selectedActivity.user.email})`
                                                : 'System'
                                        }
                                    />
                                    {selectedActivity.context
                                        ?.impersonator_id ? (
                                        <DetailRow
                                            label="Impersonator"
                                            value={`Admin #${selectedActivity.context.impersonator_id}`}
                                        />
                                    ) : null}
                                    <DetailRow
                                        label="When"
                                        value={
                                            selectedActivity.createdAt
                                                ? new Intl.DateTimeFormat(
                                                      'en-GB',
                                                      {
                                                          dateStyle: 'medium',
                                                          timeStyle: 'short',
                                                      },
                                                  ).format(
                                                      new Date(
                                                          selectedActivity.createdAt,
                                                      ),
                                                  )
                                                : null
                                        }
                                    />
                                    {selectedActivity.context?.server_id ? (
                                        <DetailRow
                                            label="Server"
                                            value={
                                                selectedActivity.context
                                                    .server_name
                                                    ? `${selectedActivity.context.server_name} (#${selectedActivity.context.server_id})`
                                                    : `#${selectedActivity.context.server_id}`
                                            }
                                        />
                                    ) : null}
                                    {selectedActivity.context?.target_email ? (
                                        <DetailRow
                                            label="Target email"
                                            value={
                                                selectedActivity.context
                                                    .target_email
                                            }
                                        />
                                    ) : null}
                                    {selectedActivity.context?.admin_audit ? (
                                        <DetailRow
                                            label="Target account status"
                                            value={
                                                selectedActivity.context
                                                    .admin_audit.account_matched
                                                    ? `Existing user (#${selectedActivity.context.admin_audit.target_user_id})`
                                                    : 'No matching user account'
                                            }
                                        />
                                    ) : null}
                                    {selectedActivity.context?.outcome ? (
                                        <DetailRow
                                            label="Outcome"
                                            value={formatActivityOutcome(
                                                selectedActivity.context
                                                    .outcome,
                                            )}
                                        />
                                    ) : null}
                                    {selectedActivity.context
                                        ?.revoked_subusers_count ? (
                                        <DetailRow
                                            label="Revoked subusers"
                                            value={`${selectedActivity.context.revoked_subusers_count}`}
                                        />
                                    ) : null}
                                    {selectedActivity.context?.signal ? (
                                        <DetailRow
                                            label="Power signal"
                                            value={
                                                selectedActivity.context.signal
                                            }
                                        />
                                    ) : null}
                                    <PermissionPillRow
                                        label="Assigned permissions"
                                        permissions={
                                            selectedActivity.context
                                                ?.permissions
                                        }
                                    />
                                    <PermissionPillRow
                                        label="Previous permissions"
                                        permissions={
                                            selectedActivity.context
                                                ?.previous_permissions
                                        }
                                    />
                                    <PermissionPillRow
                                        label="Removed permissions"
                                        permissions={
                                            selectedActivity.context
                                                ?.removed_permissions
                                        }
                                    />
                                    <DetailRow
                                        label="Method & Path"
                                        value={`${selectedActivity.method} ${selectedActivity.path}`}
                                    />
                                    <DetailRow
                                        label="Status Code"
                                        value={
                                            selectedActivity.statusCode?.toString() ??
                                            null
                                        }
                                    />
                                    <DetailRow
                                        label="Route"
                                        value={selectedActivity.routeName}
                                    />
                                    <DetailRow
                                        label="Device"
                                        value={deviceLabel(
                                            selectedActivity.userAgent,
                                        )}
                                    />
                                    <DetailRow
                                        label="Browser details"
                                        value={selectedActivity.userAgent}
                                    />
                                </div>
                            </>
                        ) : null}
                    </DialogContent>
                </Dialog>
            </AdminLayout>
        </AppLayout>
    );
}
