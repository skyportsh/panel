import { router, useForm } from '@inertiajs/react';
import { Network, Plus, Star, Trash2 } from 'lucide-react';
import { useRef, useState } from 'react';
import type { PaginatedData } from '@/components/admin/data-table';
import {
    type CargoVariable,
    ServerVariableFields,
    variableValues,
} from '@/components/admin/server-variable-fields';
import { ServerTransferProgress } from '@/components/admin/server-transfer-progress';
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
import { Input } from '@/components/ui/input';
import { Label } from '@/components/ui/label';
import { PlaceholderPattern } from '@/components/ui/placeholder-pattern';
import { SearchableSelect } from '@/components/ui/searchable-select';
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
import { useServerTransfer } from '@/hooks/use-server-transfer';
import type { ServerTransferSnapshot } from '@/lib/server-transfer';
import { cn } from '@/lib/utils';
import {
    transfer as transferRoute,
    updateStartup as updateStartupRoute,
} from '@/routes/admin/servers';
import {
    destroy as destroyAllocationRoute,
    store as storeAllocationRoute,
} from '@/routes/admin/servers/allocations';
import { update as updatePrimaryAllocationRoute } from '@/routes/admin/servers/allocations/primary';
import { cancel as cancelTransferRoute } from '@/routes/admin/servers/transfer';

export type UserOption = {
    id: number;
    name: string;
    email: string;
};

export type NodeOption = {
    id: number;
    name: string;
};

export type CargoOption = {
    id: number;
    name: string;
    docker_images: Array<{ image: string; label: string }>;
    variables: CargoVariable[];
};

export type AllocationOption = {
    id: number;
    node_id: number;
    bind_ip: string;
    port: number;
    ip_alias: string | null;
    server_id: number | null;
};

export type ServerAllocationEntry = {
    id: number;
    bind_ip: string;
    port: number;
    ip_alias: string | null;
    is_primary: boolean;
};

export type AdminServer = {
    id: number;
    name: string;
    memory_mib: number;
    cpu_limit: number;
    cpu_pinning: string | null;
    io_weight: number;
    disk_mib: number;
    backup_limit: number;
    allocation_limit: number | null;
    database_limit: number;
    databases_count?: number;
    transfer: ServerTransferSnapshot | null;
    startup_command: string;
    startup_command_override: string | null;
    docker_image_override: string | null;
    docker_image: string | null;
    variables: Record<string, string>;
    status: string;
    suspended_at?: string | null;
    last_error: string | null;
    skip_install_script?: boolean;
    created_at: string;
    updated_at: string;
    allocation: Omit<AllocationOption, 'node_id' | 'server_id'> | null;
    allocations: ServerAllocationEntry[];
    user: UserOption;
    node: NodeOption;
    cargo: Pick<CargoOption, 'id' | 'name'>;
};

export type ServerFormData = {
    name: string;
    user_id: number | '';
    node_id: number | '';
    cargo_id: number | '';
    allocation_id: number | '';
    memory_mib: number;
    cpu_limit: number;
    cpu_pinning: string;
    io_weight: number;
    disk_mib: number;
    backup_limit: number;
    allocation_limit: number | '';
    database_limit: number;
    skip_install_script: boolean;
};

export type CreateServerFormData = ServerFormData & {
    docker_image: string;
    variables: Record<string, string>;
};

export const automaticImage = 'automatic';

export type ServerFieldSetter = (
    key: keyof ServerFormData,
    value: ServerFormData[keyof ServerFormData],
) => void;

export function formatLimit(value: number, suffix: string): string {
    return `${value.toLocaleString()} ${suffix}`;
}

export function formatCpuLimit(value: number): string {
    return value === 0 ? 'Unlimited' : `${value}%`;
}

export function statusLabel(status: string): string {
    switch (status) {
        case 'running':
            return 'Running';
        case 'installing':
            return 'Installing';
        case 'starting':
            return 'Starting';
        case 'offline':
            return 'Offline';
        case 'install_failed':
            return 'Install failed';
        default:
            return 'Installing';
    }
}

export function StackedStatCard({
    label,
    value,
    description,
    valueClassName,
}: {
    label: string;
    value: string;
    description?: string;
    valueClassName?: string;
}) {
    return (
        <div className="overflow-hidden rounded-lg bg-muted/40">
            <div className="px-4 py-2.5">
                <span className="text-xs font-medium text-muted-foreground">
                    {label}
                </span>
            </div>
            <div className="rounded-lg border border-border/70 bg-background p-5">
                <p
                    className={cn(
                        'text-3xl font-semibold text-foreground',
                        valueClassName,
                    )}
                >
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

export function OptionSelect({
    value,
    onChange,
    options,
    placeholder,
    renderLabel,
    renderDescription,
    disabled = false,
}: {
    value: number | '';
    onChange: (value: number) => void;
    options: Array<{ id: number }>;
    placeholder: string;
    renderLabel: (option: any) => string;
    renderDescription?: (option: any) => string | undefined;
    disabled?: boolean;
}) {
    const searchableOptions = options.map((option) => ({
        value: String(option.id),
        label: renderLabel(option),
        description: renderDescription?.(option),
    }));

    return (
        <SearchableSelect
            options={searchableOptions}
            value={value === '' ? '' : String(value)}
            onValueChange={(v) => onChange(Number(v))}
            placeholder={placeholder}
            disabled={disabled}
        />
    );
}

export function ServerFormFields({
    data,
    setData,
    errors,
    users,
    nodes,
    allocations,
    cargo,
    lockPlacement,
}: {
    data: ServerFormData;
    setData: <K extends keyof ServerFormData>(
        key: K,
        value: ServerFormData[K],
    ) => void;
    errors: Partial<Record<keyof ServerFormData, string>>;
    users: UserOption[];
    nodes: NodeOption[];
    allocations: AllocationOption[];
    cargo: CargoOption[];
    lockPlacement?: boolean;
}) {
    const availableAllocations = allocations.filter(
        (allocation) =>
            allocation.node_id === data.node_id &&
            (allocation.server_id === null ||
                allocation.id === data.allocation_id),
    );

    return (
        <div className="grid gap-4">
            <div className="grid gap-2">
                <Label htmlFor="server-name">Name</Label>
                <Input
                    id="server-name"
                    value={data.name}
                    onChange={(event) => setData('name', event.target.value)}
                    placeholder="Paper Survival"
                    required
                />
                <InputError message={errors.name} />
            </div>

            <div className="grid gap-2">
                <Label htmlFor="server-user">User</Label>
                <OptionSelect
                    value={data.user_id}
                    onChange={(value) => setData('user_id', value)}
                    options={users}
                    placeholder="Choose a user"
                    renderLabel={(user: UserOption) => user.name}
                    renderDescription={(user: UserOption) => user.email}
                />
                <InputError message={errors.user_id} />
            </div>

            <div className="grid gap-2 sm:grid-cols-2 sm:gap-4">
                <div className="grid gap-2">
                    <Label htmlFor="server-node">Node</Label>
                    <OptionSelect
                        value={data.node_id}
                        onChange={(value) => {
                            setData('node_id', value);
                            setData('allocation_id', '');
                        }}
                        options={nodes}
                        placeholder="Choose a node"
                        renderLabel={(node: NodeOption) => node.name}
                        disabled={lockPlacement}
                    />
                    <InputError message={errors.node_id} />
                </div>
                <div className="grid gap-2">
                    <Label htmlFor="server-cargo">Cargo</Label>
                    <OptionSelect
                        value={data.cargo_id}
                        onChange={(value) => setData('cargo_id', value)}
                        options={cargo}
                        placeholder="Choose a cargo"
                        renderLabel={(cargoItem: CargoOption) => cargoItem.name}
                        disabled={lockPlacement}
                    />
                    <InputError message={errors.cargo_id} />
                </div>
            </div>

            <div className="grid gap-2">
                <Label htmlFor="server-allocation">Primary allocation</Label>
                <OptionSelect
                    value={data.allocation_id}
                    onChange={(value) => setData('allocation_id', value)}
                    options={availableAllocations}
                    placeholder={
                        data.node_id === ''
                            ? 'Choose a node first'
                            : 'Choose an allocation'
                    }
                    renderLabel={(allocation: AllocationOption) =>
                        `${allocation.ip_alias ?? allocation.bind_ip}:${allocation.port}`
                    }
                />
                <InputError message={errors.allocation_id} />
            </div>

            <div className="grid gap-2 sm:grid-cols-3 sm:gap-4">
                <div className="grid gap-2">
                    <Label htmlFor="server-memory">Memory (MiB)</Label>
                    <Input
                        id="server-memory"
                        type="number"
                        min={1}
                        value={data.memory_mib}
                        onChange={(event) =>
                            setData('memory_mib', Number(event.target.value))
                        }
                        required
                    />
                    <InputError message={errors.memory_mib} />
                </div>
                <div className="grid gap-2">
                    <Label htmlFor="server-cpu">CPU (%)</Label>
                    <Input
                        id="server-cpu"
                        type="number"
                        min={0}
                        value={data.cpu_limit}
                        onChange={(event) =>
                            setData('cpu_limit', Number(event.target.value))
                        }
                        required
                    />
                    <InputError message={errors.cpu_limit} />
                </div>
                <div className="grid gap-2">
                    <Label htmlFor="server-disk">Disk (MiB)</Label>
                    <Input
                        id="server-disk"
                        type="number"
                        min={1}
                        value={data.disk_mib}
                        onChange={(event) =>
                            setData('disk_mib', Number(event.target.value))
                        }
                        required
                    />
                    <InputError message={errors.disk_mib} />
                </div>
                <div className="grid gap-2">
                    <Label htmlFor="server-backup-limit">Backup limit</Label>
                    <Input
                        id="server-backup-limit"
                        type="number"
                        min={0}
                        value={data.backup_limit}
                        onChange={(event) =>
                            setData('backup_limit', Number(event.target.value))
                        }
                        required
                    />
                    <p className="text-xs text-muted-foreground">
                        0 = backups disabled
                    </p>
                    <InputError message={errors.backup_limit} />
                </div>
                <div className="grid gap-2">
                    <Label htmlFor="server-alloc-limit">
                        Extra allocation limit
                    </Label>
                    <Input
                        id="server-alloc-limit"
                        type="number"
                        min={0}
                        value={data.allocation_limit}
                        onChange={(event) =>
                            setData(
                                'allocation_limit',
                                event.target.value === ''
                                    ? ''
                                    : Number(event.target.value),
                            )
                        }
                        placeholder="Use global setting"
                    />
                    <p className="text-xs text-muted-foreground">
                        Leave empty to use the global limit from settings.
                    </p>
                    <InputError message={errors.allocation_limit} />
                </div>
                <div className="grid gap-2">
                    <Label htmlFor="server-database-limit">
                        Database limit
                    </Label>
                    <Input
                        id="server-database-limit"
                        type="number"
                        min={0}
                        value={data.database_limit}
                        onChange={(event) =>
                            setData(
                                'database_limit',
                                Number(event.target.value),
                            )
                        }
                        required
                    />
                    <p className="text-xs text-muted-foreground">
                        0 = databases disabled
                    </p>
                    <InputError message={errors.database_limit} />
                </div>
            </div>

            <div className="grid gap-2 sm:grid-cols-2 sm:gap-4">
                <div className="grid content-start gap-2">
                    <Label htmlFor="server-cpu-pinning">CPU pinning</Label>
                    <Input
                        id="server-cpu-pinning"
                        value={data.cpu_pinning}
                        onChange={(event) =>
                            setData('cpu_pinning', event.target.value)
                        }
                        placeholder="Any core"
                        className="font-mono"
                    />
                    <p className="text-xs text-muted-foreground">
                        Cores the server may run on, such as 0-3 or 0,2,4.
                        Leave empty to allow any.
                    </p>
                    <InputError message={errors.cpu_pinning} />
                </div>
                <div className="grid content-start gap-2">
                    <Label htmlFor="server-io-weight">Disk I/O weight</Label>
                    <Input
                        id="server-io-weight"
                        type="number"
                        min={10}
                        max={1000}
                        value={data.io_weight}
                        onChange={(event) =>
                            setData('io_weight', Number(event.target.value))
                        }
                        required
                    />
                    <p className="text-xs text-muted-foreground">
                        10–1000, default 500. Higher gets a bigger share of
                        the disk when servers compete.
                    </p>
                    <InputError message={errors.io_weight} />
                </div>
            </div>

            <label className="flex items-start gap-3 rounded-lg border border-border/70 px-3 py-2.5">
                <Checkbox
                    className="mt-0.5"
                    checked={data.skip_install_script}
                    onCheckedChange={(checked) =>
                        setData('skip_install_script', checked === true)
                    }
                />
                <span className="grid gap-0.5">
                    <span className="text-sm font-medium text-foreground">
                        Skip the install script
                    </span>
                    <span className="text-xs text-muted-foreground">
                        skyportd starts the server without running the cargo's
                        install script, now and on reinstalls. Use it when the
                        files are already in place.
                    </span>
                </span>
            </label>
        </div>
    );
}

export function hasFailureWarning(props: {
    flash?: { success?: string | null; warning?: string | null };
}): boolean {
    return Boolean(props.flash?.warning && !props.flash?.success);
}

export function isServerMissing(
    props: { servers?: PaginatedData<AdminServer> },
    serverId: number,
): boolean {
    const list = props.servers?.data;

    return !list || !list.some((item) => item.id === serverId);
}

export function AllocationsTab({
    server,
    allocations,
}: {
    server: AdminServer;
    allocations: AllocationOption[];
}) {
    const [selectedAllocationId, setSelectedAllocationId] =
        useState<string>('');
    const [adding, setAdding] = useState(false);
    const [settingPrimaryId, setSettingPrimaryId] = useState<number | null>(
        null,
    );
    const [removingId, setRemovingId] = useState<number | null>(null);

    const availableAllocations = allocations.filter(
        (allocation) =>
            allocation.node_id === server.node.id &&
            allocation.server_id === null,
    );

    const allocationVisitOptions = (
        successMessage: string,
        onFinish: () => void,
        onSuccess?: () => void,
    ): Parameters<typeof router.delete>[1] => ({
        preserveScroll: true,
        onSuccess: (page) => {
            onSuccess?.();
            if (hasFailureWarning(page.props)) {
                return;
            }
            toast.success(successMessage);
        },
        onError: (errors) => {
            Object.values(errors).forEach((message) => {
                toast.error(message);
            });
        },
        onFinish,
    });

    const handleAdd = (allocationId?: number) => {
        setAdding(true);

        router.post(
            storeAllocationRoute.url(server.id),
            allocationId ? { allocation_id: allocationId } : {},
            allocationVisitOptions(
                'Allocation added.',
                () => setAdding(false),
                () => setSelectedAllocationId(''),
            ),
        );
    };

    const handleSetPrimary = (allocationId: number) => {
        setSettingPrimaryId(allocationId);

        router.patch(
            updatePrimaryAllocationRoute.url(server.id),
            { allocation_id: allocationId },
            allocationVisitOptions('Primary allocation updated.', () =>
                setSettingPrimaryId(null),
            ),
        );
    };

    const handleRemove = (allocationId: number) => {
        setRemovingId(allocationId);

        router.delete(
            destroyAllocationRoute.url({
                server: server.id,
                allocation: allocationId,
            }),
            allocationVisitOptions('Allocation removed.', () =>
                setRemovingId(null),
            ),
        );
    };

    return (
        <div className="max-w-3xl space-y-6">
            <div className="space-y-3">
                <div>
                    <h3 className="text-sm font-semibold text-foreground">
                        Add port allocation
                    </h3>
                    <p className="mt-1 text-xs text-muted-foreground">
                        Assign an extra port from {server.node.name} to this
                        server. Resource and port updates apply immediately when
                        offline, or on the next restart.
                    </p>
                </div>

                <div className="flex flex-wrap items-center gap-2">
                    <div className="min-w-[260px] flex-1">
                        <SearchableSelect
                            options={availableAllocations.map((allocation) => ({
                                value: String(allocation.id),
                                label: `${allocation.ip_alias ?? allocation.bind_ip}:${allocation.port}`,
                                description: allocation.ip_alias
                                    ? `${allocation.bind_ip}:${allocation.port}`
                                    : undefined,
                            }))}
                            value={selectedAllocationId}
                            onValueChange={setSelectedAllocationId}
                            placeholder={
                                availableAllocations.length > 0
                                    ? 'Choose an available port'
                                    : 'No available allocations on this node'
                            }
                            searchPlaceholder="Search IP or port…"
                            disabled={
                                availableAllocations.length === 0 || adding
                            }
                        />
                    </div>
                    <Button
                        type="button"
                        disabled={!selectedAllocationId || adding}
                        onClick={() => handleAdd(Number(selectedAllocationId))}
                    >
                        {adding ? <Spinner /> : <Plus className="h-4 w-4" />}
                        Add selected
                    </Button>
                    <Button
                        type="button"
                        variant="outline"
                        disabled={availableAllocations.length === 0 || adding}
                        onClick={() => handleAdd()}
                    >
                        Auto-assign
                    </Button>
                </div>
            </div>

            <div className="space-y-3">
                <div className="flex items-center justify-between">
                    <h3 className="text-sm font-semibold text-foreground">
                        Assigned allocations ({server.allocations.length})
                    </h3>
                    <span className="text-xs text-muted-foreground">
                        Extra limit:{' '}
                        {server.allocation_limit === null
                            ? 'Global setting'
                            : server.allocation_limit}
                    </span>
                </div>

                {server.allocations.length === 0 ? (
                    <div className="rounded-lg border border-dashed border-border/70 px-4 py-6 text-center text-xs text-muted-foreground">
                        No allocations assigned to this server.
                    </div>
                ) : (
                    <div className="grid gap-2 sm:grid-cols-2">
                        {server.allocations.map((allocation) => {
                            const displayAddress = allocation.ip_alias
                                ? `${allocation.ip_alias}:${allocation.port}`
                                : `${allocation.bind_ip}:${allocation.port}`;
                            const isSettingPrimary =
                                settingPrimaryId === allocation.id;
                            const isRemoving = removingId === allocation.id;

                            return (
                                <div
                                    key={allocation.id}
                                    className="group relative flex items-center gap-3 rounded-xl border border-border/70 bg-muted/20 px-1 py-1"
                                >
                                    <div className="relative flex h-14 w-14 shrink-0 items-center justify-center overflow-hidden rounded-lg bg-background text-muted-foreground shadow-xs ring-1 ring-border/60">
                                        <PlaceholderPattern
                                            patternSize={4}
                                            className="pointer-events-none absolute inset-0 size-full stroke-current opacity-[0.12]"
                                        />
                                        <Network className="relative h-4 w-4" />
                                    </div>
                                    <div className="min-w-0 flex-1 pl-2">
                                        <div className="flex items-center gap-2">
                                            <code className="truncate text-sm font-medium text-foreground">
                                                {displayAddress}
                                            </code>
                                            {allocation.is_primary ? (
                                                <span className="inline-flex items-center gap-1 rounded-full bg-primary/10 px-2 py-0.5 text-[11px] font-medium text-primary">
                                                    <Star className="h-2.5 w-2.5 fill-current" />
                                                    Primary
                                                </span>
                                            ) : null}
                                        </div>
                                        <p className="truncate text-xs text-muted-foreground">
                                            {allocation.ip_alias
                                                ? `${allocation.bind_ip}:${allocation.port}`
                                                : `Port ${allocation.port}`}
                                        </p>
                                    </div>
                                    {!allocation.is_primary ? (
                                        <div className="flex items-center gap-1 pr-2">
                                            <Tooltip>
                                                <TooltipTrigger asChild>
                                                    <Button
                                                        type="button"
                                                        variant="ghost"
                                                        size="icon"
                                                        className="h-8 w-8 text-muted-foreground"
                                                        disabled={
                                                            isSettingPrimary
                                                        }
                                                        onClick={() =>
                                                            handleSetPrimary(
                                                                allocation.id,
                                                            )
                                                        }
                                                    >
                                                        {isSettingPrimary ? (
                                                            <Spinner className="h-3.5 w-3.5" />
                                                        ) : (
                                                            <Star className="h-3.5 w-3.5" />
                                                        )}
                                                    </Button>
                                                </TooltipTrigger>
                                                <TooltipContent>
                                                    Make primary
                                                </TooltipContent>
                                            </Tooltip>
                                            <AlertDialog>
                                                <Tooltip>
                                                    <TooltipTrigger asChild>
                                                        <AlertDialogTrigger
                                                            asChild
                                                        >
                                                            <Button
                                                                type="button"
                                                                variant="ghost"
                                                                size="icon"
                                                                className="h-8 w-8 text-muted-foreground hover:text-destructive"
                                                                disabled={
                                                                    isRemoving
                                                                }
                                                            >
                                                                {isRemoving ? (
                                                                    <Spinner className="h-3.5 w-3.5" />
                                                                ) : (
                                                                    <Trash2 className="h-3.5 w-3.5" />
                                                                )}
                                                            </Button>
                                                        </AlertDialogTrigger>
                                                    </TooltipTrigger>
                                                    <TooltipContent>
                                                        Remove allocation
                                                    </TooltipContent>
                                                </Tooltip>
                                                <AlertDialogContent>
                                                    <AlertDialogHeader>
                                                        <AlertDialogTitle>
                                                            Remove allocation
                                                        </AlertDialogTitle>
                                                        <AlertDialogDescription>
                                                            Are you sure you
                                                            want to remove{' '}
                                                            <code className="rounded bg-muted px-1.5 py-0.5 font-medium">
                                                                {displayAddress}
                                                            </code>{' '}
                                                            from this server?
                                                        </AlertDialogDescription>
                                                    </AlertDialogHeader>
                                                    <AlertDialogFooter>
                                                        <AlertDialogCancel>
                                                            Cancel
                                                        </AlertDialogCancel>
                                                        <AlertDialogAction
                                                            onClick={() =>
                                                                handleRemove(
                                                                    allocation.id,
                                                                )
                                                            }
                                                        >
                                                            Remove
                                                        </AlertDialogAction>
                                                    </AlertDialogFooter>
                                                </AlertDialogContent>
                                            </AlertDialog>
                                        </div>
                                    ) : null}
                                </div>
                            );
                        })}
                    </div>
                )}
            </div>
        </div>
    );
}

export function TransferTab({
    server,
    nodes,
    allocations,
    onClose,
}: {
    server: AdminServer;
    nodes: NodeOption[];
    allocations: AllocationOption[];
    onClose: () => void;
}) {
    const [targetNodeId, setTargetNodeId] = useState<string>('');
    const [targetAllocationId, setTargetAllocationId] = useState<string>('');
    const [submitting, setSubmitting] = useState(false);
    const [cancelling, setCancelling] = useState(false);
    const { transfer, watch } = useServerTransfer(server.id, server.transfer);

    const targetAllocations = allocations.filter(
        (a) => a.node_id === Number(targetNodeId) && !a.server_id,
    );

    const otherNodes = nodes.filter((n) => n.id !== server.node.id);

    const handleTransfer = () => {
        setSubmitting(true);
        router.post(
            transferRoute.url(server.id),
            {
                target_node_id: Number(targetNodeId),
                target_allocation_id: Number(targetAllocationId),
            },
            {
                preserveScroll: true,
                onSuccess: (page) => {
                    watch();
                    if (hasFailureWarning(page.props)) {
                        return;
                    }
                    setTargetNodeId('');
                    setTargetAllocationId('');
                    toast.success('Transfer initiated.');
                },
                onError: (errors) =>
                    Object.values(errors).forEach((m) => {
                        toast.error(m);
                    }),
                onFinish: () => setSubmitting(false),
            },
        );
    };

    const handleCancel = () => {
        setCancelling(true);
        router.post(
            cancelTransferRoute.url(server.id),
            {},
            {
                preserveScroll: true,
                onSuccess: (page) => {
                    watch();
                    if (hasFailureWarning(page.props)) {
                        if (
                            isServerMissing(
                                page.props as {
                                    servers?: PaginatedData<AdminServer>;
                                },
                                server.id,
                            )
                        ) {
                            onClose();
                        }
                        return;
                    }
                    toast.success('Transfer cancelled.');
                },
                onError: (errors) =>
                    Object.values(errors).forEach((m) => {
                        toast.error(m);
                    }),
                onFinish: () => setCancelling(false),
            },
        );
    };

    if (transfer?.is_active) {
        return (
            <div className="max-w-xl space-y-4">
                <ServerTransferProgress
                    transfer={transfer}
                    onCancel={handleCancel}
                    cancelling={cancelling}
                />
            </div>
        );
    }

    return (
        <div className="max-w-xl space-y-4">
            {transfer && <ServerTransferProgress transfer={transfer} />}
            <div className="grid gap-2">
                <Label>Current node</Label>
                <Input value={server.node.name} disabled />
            </div>
            <div className="grid gap-2">
                <Label>Target node</Label>
                <SearchableSelect
                    options={otherNodes.map((n) => ({
                        value: String(n.id),
                        label: n.name,
                    }))}
                    value={targetNodeId}
                    onValueChange={(v) => {
                        setTargetNodeId(v);
                        setTargetAllocationId('');
                    }}
                    placeholder="Select a node"
                    searchPlaceholder="Search nodes…"
                />
            </div>
            {targetNodeId && (
                <div className="grid gap-2">
                    <Label>Target allocation</Label>
                    <Select
                        value={targetAllocationId}
                        onValueChange={setTargetAllocationId}
                    >
                        <SelectTrigger>
                            <SelectValue placeholder="Select an allocation" />
                        </SelectTrigger>
                        <SelectContent>
                            {targetAllocations.length > 0 ? (
                                targetAllocations.map((a) => (
                                    <SelectItem key={a.id} value={String(a.id)}>
                                        {a.bind_ip}:{a.port}
                                        {a.ip_alias ? ` (${a.ip_alias})` : ''}
                                    </SelectItem>
                                ))
                            ) : (
                                <SelectItem value="none" disabled>
                                    No available allocations
                                </SelectItem>
                            )}
                        </SelectContent>
                    </Select>
                    <p className="text-xs text-muted-foreground">
                        Only unassigned allocations are shown.
                    </p>
                </div>
            )}
            <Button
                onClick={handleTransfer}
                disabled={!targetNodeId || !targetAllocationId || submitting}
            >
                {submitting && <Spinner />}
                Start transfer
            </Button>
        </div>
    );
}

export function StartupTab({
    server,
    variables,
    onClose,
}: {
    server: AdminServer;
    variables: CargoVariable[];
    onClose: () => void;
}) {
    const startupForm = useForm({
        startup_command_override: server.startup_command_override ?? '',
        docker_image_override: server.docker_image_override ?? '',
        variables: variableValues(variables, server.variables),
    });
    const minimumMs = 500;
    const startupSubmitStart = useRef(0);
    const [savingStartup, setSavingStartup] = useState(false);

    const submitStartup = (event: React.FormEvent<HTMLFormElement>) => {
        event.preventDefault();

        startupForm.patch(updateStartupRoute.url(server.id), {
            preserveScroll: true,
            onStart: () => {
                startupSubmitStart.current = Date.now();
                setSavingStartup(true);
            },
            onFinish: () => {
                const remaining =
                    minimumMs - (Date.now() - startupSubmitStart.current);
                setTimeout(
                    () => setSavingStartup(false),
                    Math.max(0, remaining),
                );
            },
            onSuccess: (page) => {
                if (hasFailureWarning(page.props)) {
                    onClose();
                    return;
                }
                startupForm.setDefaults();
                toast.success('Startup settings updated');
            },
            onError: (errors) => {
                Object.values(errors).forEach((message) => {
                    toast.error(message);
                });
            },
        });
    };

    return (
        <form onSubmit={submitStartup} className="max-w-2xl space-y-6">
            <div className="space-y-4">
                {server.startup_command ? (
                    <div className="grid gap-2">
                        <Label>Default startup command</Label>
                        <code className="rounded-md border border-border/70 bg-muted/30 px-3 py-2 text-xs text-muted-foreground">
                            {server.startup_command}
                        </code>
                        <p className="text-xs text-muted-foreground">
                            This is the cargo's default. Override it below if
                            needed.
                        </p>
                    </div>
                ) : null}

                <div className="grid gap-2">
                    <Label htmlFor="startup-override">
                        Startup command override
                    </Label>
                    <Input
                        id="startup-override"
                        value={startupForm.data.startup_command_override}
                        onChange={(event) =>
                            startupForm.setData(
                                'startup_command_override',
                                event.target.value,
                            )
                        }
                        placeholder="Leave empty to use cargo default"
                    />
                    <InputError
                        message={startupForm.errors.startup_command_override}
                    />
                    <p className="text-xs text-muted-foreground">
                        Leave empty to use the cargo's default startup command.
                        This will be shown to the user as read-only.
                    </p>
                </div>

                <div className="grid gap-2">
                    <Label htmlFor="docker-image-override">
                        Docker image override
                    </Label>
                    <Input
                        id="docker-image-override"
                        value={startupForm.data.docker_image_override}
                        onChange={(event) =>
                            startupForm.setData(
                                'docker_image_override',
                                event.target.value,
                            )
                        }
                        placeholder="Leave empty to use user's selection"
                    />
                    <InputError
                        message={startupForm.errors.docker_image_override}
                    />
                    <p className="text-xs text-muted-foreground">
                        Leave empty to let the user choose from the cargo's
                        images. When set, this takes priority over the user's
                        choice.
                    </p>
                </div>
            </div>

            {variables.length > 0 ? (
                <div className="space-y-4">
                    <div>
                        <h3 className="text-sm font-semibold text-foreground">
                            Variables
                        </h3>
                        <p className="mt-1 text-xs text-muted-foreground">
                            Changes apply on the next restart. Variables used by
                            the install script, such as a game version, also
                            require a reinstall.
                        </p>
                    </div>
                    <ServerVariableFields
                        variables={variables}
                        values={startupForm.data.variables}
                        errors={startupForm.errors}
                        onChange={(values) =>
                            startupForm.setData('variables', values)
                        }
                    />
                </div>
            ) : null}

            <div className="flex items-center gap-4">
                <Button
                    type="submit"
                    disabled={
                        savingStartup ||
                        startupForm.processing ||
                        !startupForm.isDirty
                    }
                >
                    {(savingStartup || startupForm.processing) && <Spinner />}
                    Save startup settings
                </Button>
            </div>
        </form>
    );
}
