import { Link, router, useForm } from '@inertiajs/react';
import { Copy, ExternalLink, Plus, Server as ServerIcon, Trash2 } from 'lucide-react';
import { useRef, useState } from 'react';
import {
    bulkDestroy as bulkDestroyAllocations,
    destroy as destroyAllocation,
    store as storeAllocation,
} from '@/routes/admin/nodes/allocations';
import { ConfirmDeleteDialog } from '@/components/admin/data-table';
import { Checkbox } from '@/components/ui/checkbox';
import { CountryFlagOption } from '@/components/country-flag';
import InputError from '@/components/input-error';
import ServerStatusIndicator from '@/components/server-status-indicator';
import { toast } from '@/components/ui/sonner';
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
import { Button } from '@/components/ui/button';
import {
    Dialog,
    DialogContent,
    DialogDescription,
    DialogHeader,
    DialogTitle,
} from '@/components/ui/dialog';
import { Input } from '@/components/ui/input';
import { Label } from '@/components/ui/label';
import {
    Select,
    SelectContent,
    SelectItem,
    SelectTrigger,
} from '@/components/ui/select';
import { Spinner } from '@/components/ui/spinner';
import { Switch } from '@/components/ui/switch';
import {
    Tooltip,
    TooltipContent,
    TooltipProvider,
    TooltipTrigger,
} from '@/components/ui/tooltip';
import { formatDate } from '@/lib/format';
import { cn } from '@/lib/utils';

export type LocationOption = {
    id: number;
    name: string;
    country: string;
};

export type AllocationServer = {
    id: number;
    name: string;
    status: string;
    suspended: boolean;
    memory_mib: number;
    disk_mib: number;
    cpu_limit: number;
    is_primary: boolean;
    owner?: {
        id: number;
        name: string;
        email: string;
    } | null;
    cargo?: {
        id: number;
        name: string;
    } | null;
};

export type NodeAllocation = {
    id: number;
    bind_ip: string;
    port: number;
    ip_alias: string | null;
    is_assigned: boolean;
    server?: AllocationServer | null;
};

export type AdminNode = {
    id: number;
    name: string;
    fqdn: string;
    daemon_port: number;
    sftp_port: number;
    use_ssl: boolean;
    created_at: string;
    updated_at: string;
    location: LocationOption;
    allocations: NodeAllocation[];
    status?: string;
    connection_status?: 'online' | 'offline' | 'configured' | 'draft';
    last_seen_at?: string;
    daemon_uuid?: string;
    daemon_version?: string;
    enrolled_at?: string;
    description?: string | null;
    memory_mib?: number;
    memory_overallocate?: number;
    disk_mib?: number;
    disk_overallocate?: number;
    maintenance_mode?: boolean;
    system_info?: Record<string, string | number> | null;
};

export type NodeFormData = {
    name: string;
    location_id: number | '';
    fqdn: string;
    daemon_port: number;
    sftp_port: number;
    use_ssl: boolean;
};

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

export function resolveNodePresence(
    node: AdminNode,
): 'online' | 'offline' | 'unconfigured' {
    const status = node.connection_status ?? node.status ?? 'draft';

    if (!node.daemon_uuid || status === 'draft' || status === 'configured') {
        return 'unconfigured';
    }

    return status === 'online' ? 'online' : 'offline';
}

export function formatDetailedRelativeTime(
    value: string | null | undefined,
    now: number,
): string {
    if (!value) {
        return 'never';
    }

    const seconds = Math.max(
        0,
        Math.round((now - new Date(value).getTime()) / 1000),
    );

    if (seconds < 60) {
        return 'just now';
    }

    const minutes = Math.round(seconds / 60);
    if (minutes < 60) {
        return `${minutes} minute${minutes === 1 ? '' : 's'} ago`;
    }

    const hours = Math.round(minutes / 60);
    if (hours < 24) {
        return `${hours} hour${hours === 1 ? '' : 's'} ago`;
    }

    const days = Math.round(hours / 24);
    return `${days} day${days === 1 ? '' : 's'} ago`;
}

export function NodeConnectionIndicator({
    node,
    now,
}: {
    node: AdminNode;
    now: number;
}) {
    const presence = resolveNodePresence(node);
    const status =
        presence === 'online'
            ? 'running'
            : presence === 'offline'
              ? 'offline'
              : 'pending';

    return (
        <ServerStatusIndicator
            status={status}
            tooltipContent={
                presence === 'online' ? (
                    <div className="space-y-0.5 text-left">
                        <p className="text-sm font-medium">Online</p>
                        <p className="text-xs text-muted-foreground">
                            {node.daemon_version
                                ? `skyportd ${node.daemon_version}`
                                : 'skyportd unknown'}
                        </p>
                    </div>
                ) : presence === 'offline' ? (
                    <div className="space-y-0.5 text-left">
                        <p className="text-sm font-medium">Offline</p>
                        <p className="text-xs text-muted-foreground">
                            Last seen{' '}
                            {formatDetailedRelativeTime(node.last_seen_at, now)}
                        </p>
                    </div>
                ) : (
                    <p className="text-sm font-medium">Not configured yet</p>
                )
            }
        />
    );
}

export function LocationSelect({
    value,
    onChange,
    locations,
}: {
    value: number | '';
    onChange: (value: number) => void;
    locations: LocationOption[];
}) {
    const selectedLocation = locations.find(
        (location) => location.id === value,
    );

    return (
        <Select
            value={value === '' ? '' : String(value)}
            onValueChange={(selected) => onChange(Number(selected))}
        >
            <SelectTrigger className="w-full">
                <span
                    className={cn(
                        'truncate',
                        !selectedLocation && 'text-muted-foreground',
                    )}
                >
                    {selectedLocation
                        ? selectedLocation.name
                        : 'Choose a location'}
                </span>
            </SelectTrigger>
            <SelectContent>
                {locations.map((location) => (
                    <SelectItem key={location.id} value={String(location.id)}>
                        <span className="flex items-center gap-2">
                            <CountryFlagOption countryName={location.country} />
                            <span className="text-muted-foreground">·</span>
                            <span>{location.name}</span>
                        </span>
                    </SelectItem>
                ))}
            </SelectContent>
        </Select>
    );
}

export function NodeFormFields({
    data,
    setData,
    errors,
    locations,
}: {
    data: NodeFormData;
    setData: <K extends keyof NodeFormData>(
        key: K,
        value: NodeFormData[K],
    ) => void;
    errors: Partial<Record<keyof NodeFormData, string>>;
    locations: LocationOption[];
}) {
    return (
        <div className="grid gap-4">
            <div className="grid gap-2">
                <Label htmlFor="node-name">Name</Label>
                <Input
                    id="node-name"
                    value={data.name}
                    onChange={(event) => setData('name', event.target.value)}
                    placeholder="London 01"
                    required
                />
                <InputError message={errors.name} />
            </div>

            <div className="grid gap-2">
                <Label>Location</Label>
                <LocationSelect
                    value={data.location_id}
                    onChange={(value) => setData('location_id', value)}
                    locations={locations}
                />
                <InputError message={errors.location_id} />
            </div>

            <div className="grid gap-2">
                <Label htmlFor="node-fqdn">FQDN</Label>
                <Input
                    id="node-fqdn"
                    value={data.fqdn}
                    onChange={(event) => setData('fqdn', event.target.value)}
                    placeholder="node-01.example.com"
                    required
                />
                <InputError message={errors.fqdn} />
            </div>

            <div className="grid grid-cols-2 gap-4">
                <div className="grid gap-2">
                    <Label htmlFor="node-daemon-port">Daemon port</Label>
                    <Input
                        id="node-daemon-port"
                        type="number"
                        value={data.daemon_port}
                        onChange={(event) =>
                            setData('daemon_port', Number(event.target.value))
                        }
                        min={1}
                        max={65535}
                        required
                    />
                    <InputError message={errors.daemon_port} />
                </div>

                <div className="grid gap-2">
                    <Label htmlFor="node-sftp-port">SFTP port</Label>
                    <Input
                        id="node-sftp-port"
                        type="number"
                        value={data.sftp_port}
                        onChange={(event) =>
                            setData('sftp_port', Number(event.target.value))
                        }
                        min={1}
                        max={65535}
                        required
                    />
                    <InputError message={errors.sftp_port} />
                </div>
            </div>

            <div className="flex items-center justify-between">
                <div>
                    <Label htmlFor="node-use-ssl">SSL</Label>
                    <p className="text-xs text-muted-foreground">
                        Enable secure daemon connections for this node.
                    </p>
                </div>
                <Switch
                    id="node-use-ssl"
                    checked={data.use_ssl}
                    onCheckedChange={(checked) => setData('use_ssl', checked)}
                />
            </div>
        </div>
    );
}

export function csrfToken(): string {
    return (
        document.querySelector<HTMLMetaElement>('meta[name="csrf-token"]')
            ?.content ?? ''
    );
}

export type ConfigurationData = {
    token: string;
    expires_at: string;
    status: string;
};

export type AllocationFormData = {
    mode: 'single' | 'range';
    bind_ip: string;
    ip_alias: string;
    port: string;
    start_port: string;
    end_port: string;
};

export function CreateAllocationModal({
    node,
    onClose,
}: {
    node: AdminNode;
    onClose: () => void;
}) {
    const form = useForm<AllocationFormData>({
        mode: 'single',
        bind_ip: '0.0.0.0',
        ip_alias: node.fqdn,
        port: '',
        start_port: '',
        end_port: '',
    });
    const minimumMs = 500;
    const submitStart = useRef(0);
    const [submitting, setSubmitting] = useState(false);

    const submit = (event: React.FormEvent<HTMLFormElement>) => {
        event.preventDefault();
        form.post(storeAllocation.url(node.id), {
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
                toast.success('Allocation created');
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
        <Dialog open onOpenChange={(open) => !open && onClose()}>
            <DialogContent className="sm:max-w-lg">
                <DialogHeader>
                    <DialogTitle>Create allocation</DialogTitle>
                    <DialogDescription>
                        Add a single port or a port range to this node.
                    </DialogDescription>
                </DialogHeader>

                <form onSubmit={submit} className="space-y-4">
                    <div className="grid gap-2">
                        <Label>Mode</Label>
                        <Select
                            value={form.data.mode}
                            onValueChange={(value: 'single' | 'range') =>
                                form.setData('mode', value)
                            }
                        >
                            <SelectTrigger className="w-full">
                                <span>
                                    {form.data.mode === 'single'
                                        ? 'Single port'
                                        : 'Port range'}
                                </span>
                            </SelectTrigger>
                            <SelectContent>
                                <SelectItem value="single">
                                    Single port
                                </SelectItem>
                                <SelectItem value="range">
                                    Port range
                                </SelectItem>
                            </SelectContent>
                        </Select>
                    </div>

                    <div className="grid gap-2 sm:grid-cols-2 sm:gap-4">
                        <div className="grid gap-2">
                            <Label htmlFor="allocation-bind-ip">Bind IP</Label>
                            <Input
                                id="allocation-bind-ip"
                                value={form.data.bind_ip}
                                onChange={(event) =>
                                    form.setData('bind_ip', event.target.value)
                                }
                                placeholder="0.0.0.0"
                                required
                            />
                            <InputError message={form.errors.bind_ip} />
                        </div>
                        <div className="grid gap-2">
                            <Label htmlFor="allocation-ip-alias">
                                IP alias
                            </Label>
                            <Input
                                id="allocation-ip-alias"
                                value={form.data.ip_alias}
                                onChange={(event) =>
                                    form.setData('ip_alias', event.target.value)
                                }
                                placeholder={node.fqdn}
                            />
                            <InputError message={form.errors.ip_alias} />
                        </div>
                    </div>

                    {form.data.mode === 'single' ? (
                        <div className="grid gap-2">
                            <Label htmlFor="allocation-port">Port</Label>
                            <Input
                                id="allocation-port"
                                type="number"
                                min={1}
                                max={65535}
                                value={form.data.port}
                                onChange={(event) =>
                                    form.setData('port', event.target.value)
                                }
                                required
                            />
                            <InputError message={form.errors.port} />
                        </div>
                    ) : (
                        <div className="grid gap-2 sm:grid-cols-2 sm:gap-4">
                            <div className="grid gap-2">
                                <Label htmlFor="allocation-start-port">
                                    Start port
                                </Label>
                                <Input
                                    id="allocation-start-port"
                                    type="number"
                                    min={1}
                                    max={65535}
                                    value={form.data.start_port}
                                    onChange={(event) =>
                                        form.setData(
                                            'start_port',
                                            event.target.value,
                                        )
                                    }
                                    required
                                />
                                <InputError message={form.errors.start_port} />
                            </div>
                            <div className="grid gap-2">
                                <Label htmlFor="allocation-end-port">
                                    End port
                                </Label>
                                <Input
                                    id="allocation-end-port"
                                    type="number"
                                    min={1}
                                    max={65535}
                                    value={form.data.end_port}
                                    onChange={(event) =>
                                        form.setData(
                                            'end_port',
                                            event.target.value,
                                        )
                                    }
                                    required
                                />
                                <InputError message={form.errors.end_port} />
                            </div>
                        </div>
                    )}

                    <div className="flex justify-end">
                        <Button
                            type="submit"
                            size="sm"
                            disabled={submitting || form.processing}
                        >
                            {(submitting || form.processing) && <Spinner />}
                            Create allocation
                        </Button>
                    </div>
                </form>
            </DialogContent>
        </Dialog>
    );
}

export function ConfigureTab({
    node,
    onUpdateStatus,
}: {
    node: AdminNode;
    onUpdateStatus: (status: string) => void;
}) {
    const [configurationData, setConfigurationData] =
        useState<ConfigurationData | null>(null);
    const [generating, setGenerating] = useState(false);
    const [copied, setCopied] = useState(false);
    const [showReconfigureWarning, setShowReconfigureWarning] = useState(false);
    const connectionStatus = node.connection_status ?? node.status ?? 'draft';

    const currentStatus = node.daemon_uuid ? connectionStatus : 'draft';
    const requiresReconfigureWarning =
        currentStatus === 'online' || currentStatus === 'offline';

    const generateConfigurationToken = async () => {
        setGenerating(true);
        try {
            const response = await fetch(
                `/admin/nodes/${node.id}/configure-token`,
                {
                    credentials: 'same-origin',
                    headers: {
                        Accept: 'application/json',
                        'Content-Type': 'application/json',
                        'X-CSRF-TOKEN': csrfToken(),
                        'X-Requested-With': 'XMLHttpRequest',
                    },
                    method: 'POST',
                },
            );

            if (!response.ok) {
                throw new Error('Failed to generate configuration token');
            }

            const data = await response.json();
            setConfigurationData(data);
            onUpdateStatus(data.status);
            toast.success('Configuration token generated');
        } catch (error) {
            const message =
                error instanceof Error
                    ? error.message
                    : 'Failed to generate configuration token';
            toast.error(message);
        } finally {
            setGenerating(false);
        }
    };

    const requestConfigurationToken = () => {
        if (requiresReconfigureWarning) {
            setShowReconfigureWarning(true);
            return;
        }

        void generateConfigurationToken();
    };

    const copyToClipboard = async () => {
        if (configurationData?.token) {
            await navigator.clipboard.writeText(configurationData.token);
            setCopied(true);
            setTimeout(() => setCopied(false), 2000);
        }
    };

    return (
        <div className="max-w-2xl space-y-6">
            <div>
                <h3 className="text-sm font-semibold text-foreground">
                    Daemon Configuration
                </h3>
                <p className="mt-1 text-xs text-muted-foreground">
                    Manage node configuration status and generate configuration
                    tokens for daemon registration.
                </p>
            </div>

            <div className="rounded-lg border border-border/70 bg-background p-4">
                <div className="space-y-3">
                    <div className="flex items-center justify-between">
                        <span className="text-sm text-muted-foreground">
                            Status
                        </span>
                        <span
                            className={`text-sm font-medium ${
                                currentStatus === 'online'
                                    ? 'text-emerald-600 dark:text-emerald-400'
                                    : currentStatus === 'offline'
                                      ? 'text-red-600 dark:text-red-400'
                                      : currentStatus === 'configured'
                                        ? 'text-amber-600 dark:text-amber-400'
                                        : 'text-muted-foreground'
                            }`}
                        >
                            {currentStatus === 'online'
                                ? 'Online'
                                : currentStatus === 'offline'
                                  ? 'Offline'
                                  : currentStatus === 'configured'
                                    ? 'Configured'
                                    : 'Not configured yet'}
                        </span>
                    </div>

                    {node.daemon_uuid && node.last_seen_at && (
                        <div className="flex items-center justify-between">
                            <span className="text-sm text-muted-foreground">
                                Last Seen
                            </span>
                            <span className="text-sm text-foreground">
                                {formatDate(node.last_seen_at, true)}
                            </span>
                        </div>
                    )}

                    {node.daemon_uuid && (
                        <div className="flex items-center justify-between">
                            <span className="text-sm text-muted-foreground">
                                Daemon UUID
                            </span>
                            <span className="text-sm font-mono text-foreground">
                                {node.daemon_uuid}
                            </span>
                        </div>
                    )}

                    {node.daemon_version && (
                        <div className="flex items-center justify-between">
                            <span className="text-sm text-muted-foreground">
                                Daemon Version
                            </span>
                            <span className="text-sm font-medium text-foreground">
                                {node.daemon_version}
                            </span>
                        </div>
                    )}

                    {node.enrolled_at && (
                        <div className="flex items-center justify-between">
                            <span className="text-sm text-muted-foreground">
                                Enrolled At
                            </span>
                            <span className="text-sm text-foreground">
                                {formatDate(node.enrolled_at, true)}
                            </span>
                        </div>
                    )}
                </div>
            </div>

            {configurationData ? (
                <div className="rounded-lg border border-border/70 bg-muted/30 p-4">
                    <div className="space-y-3">
                        <div className="flex items-center justify-between">
                            <span className="text-sm text-muted-foreground">
                                Token
                            </span>
                            <Button
                                size="sm"
                                variant="ghost"
                                onClick={copyToClipboard}
                                className="h-7 cursor-pointer"
                            >
                                <Copy className="mr-1.5 h-3.5 w-3.5" />
                                {copied ? 'Copied!' : 'Copy'}
                            </Button>
                        </div>
                        <div className="break-all rounded bg-muted/60 px-3 py-2 font-mono text-xs text-foreground">
                            {configurationData.token}
                        </div>
                        <div className="flex items-center justify-between text-xs text-muted-foreground">
                            <span>Expires</span>
                            <span>
                                {formatDate(configurationData.expires_at, true)}
                            </span>
                        </div>
                    </div>
                </div>
            ) : null}

            <div className="flex justify-start">
                <Button
                    onClick={requestConfigurationToken}
                    disabled={generating}
                    className="cursor-pointer"
                >
                    {generating ? (
                        <>
                            <Spinner />
                            Generating...
                        </>
                    ) : (
                        'Generate Configuration Token'
                    )}
                </Button>
            </div>

            <AlertDialog
                open={showReconfigureWarning}
                onOpenChange={setShowReconfigureWarning}
            >
                <AlertDialogContent>
                    <AlertDialogHeader>
                        <AlertDialogTitle>
                            Refresh configuration token?
                        </AlertDialogTitle>
                        <AlertDialogDescription>
                            A daemon is already running for this node. If you
                            continue, you will need to reconfigure skyportd with
                            the new token before it can connect again.
                        </AlertDialogDescription>
                    </AlertDialogHeader>
                    <AlertDialogFooter>
                        <AlertDialogCancel disabled={generating}>
                            Cancel
                        </AlertDialogCancel>
                        <AlertDialogAction
                            disabled={generating}
                            onClick={(event) => {
                                event.preventDefault();
                                setShowReconfigureWarning(false);
                                void generateConfigurationToken();
                            }}
                        >
                            {generating ? <Spinner /> : null}
                            Continue
                        </AlertDialogAction>
                    </AlertDialogFooter>
                </AlertDialogContent>
            </AlertDialog>
        </div>
    );
}

/** The node's allocations: add single ports or ranges, delete free ones one by one or in bulk. */
export function NodeAllocations({ node }: { node: AdminNode }) {
    const [creating, setCreating] = useState(false);
    const [deleting, setDeleting] = useState<NodeAllocation | null>(null);
    const [selected, setSelected] = useState<Set<number>>(new Set());
    const [confirmBulk, setConfirmBulk] = useState(false);
    const [working, setWorking] = useState(false);

    const free = node.allocations.filter(
        (allocation) => !allocation.is_assigned,
    );
    const allSelected =
        free.length > 0 && free.every((a) => selected.has(a.id));
    const someSelected = free.some((a) => selected.has(a.id));
    const assigned = node.allocations.length - free.length;

    const toggle = (id: number) =>
        setSelected((current) => {
            const next = new Set(current);
            if (next.has(id)) {
                next.delete(id);
            } else {
                next.add(id);
            }
            return next;
        });

    return (
        <div className="space-y-4">
            <div className="flex flex-wrap items-center justify-between gap-4">
                <p className="text-sm text-muted-foreground">
                    {node.allocations.length} allocations · {assigned} assigned
                    · {free.length} free
                </p>
                <div className="flex items-center gap-2">
                    {selected.size > 0 && (
                        <Button
                            size="table"
                            variant="destructive"
                            onClick={() => setConfirmBulk(true)}
                        >
                            <Trash2 className="h-3.5 w-3.5" />
                            Delete {selected.size}
                        </Button>
                    )}
                    <Button size="table" onClick={() => setCreating(true)}>
                        <Plus className="h-3.5 w-3.5" />
                        Create allocation
                    </Button>
                </div>
            </div>

            {node.allocations.length > 0 ? (
                <div className="overflow-hidden rounded-lg bg-muted/40">
                    <div className="flex items-center gap-4 px-4 py-2.5">
                        <Checkbox
                            checked={
                                allSelected
                                    ? true
                                    : someSelected
                                      ? 'indeterminate'
                                      : false
                            }
                            onCheckedChange={() =>
                                setSelected(
                                    allSelected
                                        ? new Set()
                                        : new Set(free.map((a) => a.id)),
                                )
                            }
                            aria-label="Select all free allocations"
                        />
                        <span className="w-45 text-xs font-medium text-muted-foreground">
                            Bind
                        </span>
                        <span className="min-w-0 flex-1 text-xs font-medium text-muted-foreground">
                            Alias
                        </span>
                        <span className="w-28 text-xs font-medium text-muted-foreground">
                            Status
                        </span>
                        <span className="w-7" />
                    </div>
                    <div className="rounded-lg border border-border/70 bg-background p-1">
                        <TooltipProvider delayDuration={150}>
                            {node.allocations.map((allocation) => {
                                const row = (
                                    <div
                                        key={allocation.id}
                                        className="group flex items-center gap-4 rounded-md px-3 py-2 transition-colors hover:bg-muted/40"
                                    >
                                        <Checkbox
                                            checked={selected.has(allocation.id)}
                                            onCheckedChange={() =>
                                                toggle(allocation.id)
                                            }
                                            disabled={allocation.is_assigned}
                                            aria-label={`Select ${allocation.bind_ip}:${allocation.port}`}
                                        />
                                        <span className="w-45 font-mono text-xs text-foreground">
                                            {allocation.bind_ip}:{allocation.port}
                                        </span>
                                        <span className="min-w-0 flex-1 truncate text-sm text-foreground">
                                            {allocation.ip_alias || node.fqdn}
                                        </span>
                                        <span
                                            className={cn(
                                                'w-28 text-xs',
                                                allocation.is_assigned
                                                    ? 'text-foreground'
                                                    : 'text-muted-foreground',
                                            )}
                                        >
                                            {allocation.is_assigned
                                                ? 'Assigned'
                                                : 'Available'}
                                        </span>
                                        <Button
                                            size="icon"
                                            variant="ghost"
                                            className="h-7 w-7 opacity-0 transition-opacity group-hover:opacity-100 disabled:opacity-0"
                                            disabled={allocation.is_assigned}
                                            onClick={() => setDeleting(allocation)}
                                            aria-label="Delete allocation"
                                        >
                                            <Trash2 className="h-3.5 w-3.5 text-muted-foreground" />
                                        </Button>
                                    </div>
                                );

                                if (!allocation.server) {
                                    return row;
                                }

                                const srv = allocation.server;
                                const formatMib = (value: number) =>
                                    value >= 1024
                                        ? `${(value / 1024).toFixed(value % 1024 === 0 ? 0 : 1)} GiB`
                                        : `${value} MiB`;

                                return (
                                    <Tooltip key={allocation.id}>
                                        <TooltipTrigger asChild>{row}</TooltipTrigger>
                                        <TooltipContent
                                            side="top"
                                            align="start"
                                            hideArrow
                                            className="w-76 rounded-lg border border-border bg-popover p-3 text-popover-foreground shadow-lg"
                                        >
                                            <div className="space-y-2.5">
                                                <div className="flex items-start justify-between gap-2">
                                                    <div className="min-w-0">
                                                        <Link
                                                            href={`/admin/servers/${srv.id}`}
                                                            className="inline-flex items-center gap-1.5 text-sm font-semibold text-foreground hover:underline"
                                                        >
                                                            <ServerIcon className="h-3.5 w-3.5 shrink-0 text-muted-foreground" />
                                                            <span className="truncate">{srv.name}</span>
                                                            <ExternalLink className="h-3 w-3 shrink-0 text-muted-foreground" />
                                                        </Link>
                                                        <p className="text-[11px] text-muted-foreground">
                                                            Server #{srv.id} · {srv.is_primary ? 'Primary' : 'Secondary'} allocation
                                                        </p>
                                                    </div>
                                                    <span className="shrink-0 rounded bg-muted px-1.5 py-0.5 text-[10px] font-medium capitalize text-foreground">
                                                        {srv.suspended ? 'Suspended' : srv.status}
                                                    </span>
                                                </div>

                                                <div className="grid grid-cols-3 gap-2 rounded-md border border-border/60 bg-muted/40 p-2 text-[11px]">
                                                    <div>
                                                        <span className="block text-muted-foreground">RAM</span>
                                                        <span className="font-mono font-medium text-foreground">
                                                            {formatMib(srv.memory_mib)}
                                                        </span>
                                                    </div>
                                                    <div>
                                                        <span className="block text-muted-foreground">Disk</span>
                                                        <span className="font-mono font-medium text-foreground">
                                                            {formatMib(srv.disk_mib)}
                                                        </span>
                                                    </div>
                                                    <div>
                                                        <span className="block text-muted-foreground">CPU</span>
                                                        <span className="font-mono font-medium text-foreground">
                                                            {srv.cpu_limit === 0 ? 'Unlimited' : `${srv.cpu_limit}%`}
                                                        </span>
                                                    </div>
                                                </div>

                                                {(srv.owner || srv.cargo) && (
                                                    <div className="space-y-1 border-t border-border/60 pt-2 text-[11px]">
                                                        {srv.owner && (
                                                            <div className="flex items-center justify-between gap-2">
                                                                <span className="text-muted-foreground">Owner</span>
                                                                <span className="truncate font-medium text-foreground">
                                                                    {srv.owner.name} ({srv.owner.email})
                                                                </span>
                                                            </div>
                                                        )}
                                                        {srv.cargo && (
                                                            <div className="flex items-center justify-between gap-2">
                                                                <span className="text-muted-foreground">Cargo</span>
                                                                <span className="truncate font-medium text-foreground">
                                                                    {srv.cargo.name}
                                                                </span>
                                                            </div>
                                                        )}
                                                    </div>
                                                )}
                                            </div>
                                        </TooltipContent>
                                    </Tooltip>
                                );
                            })}
                        </TooltipProvider>
                    </div>
                </div>
            ) : (
                <div className="rounded-lg border border-border/70 bg-background px-4 py-10 text-center">
                    <p className="text-sm font-medium text-foreground">
                        No allocations yet
                    </p>
                    <p className="mt-1 text-sm text-muted-foreground">
                        Create a single port or a range to give servers their
                        ports.
                    </p>
                </div>
            )}

            {creating && (
                <CreateAllocationModal
                    node={node}
                    onClose={() => setCreating(false)}
                />
            )}
            <ConfirmDeleteDialog
                open={deleting !== null}
                onOpenChange={(open) => !open && setDeleting(null)}
                title={`Delete allocation ${deleting?.bind_ip}:${deleting?.port}?`}
                description="The allocation is removed from this node."
                loading={working}
                onConfirm={() => {
                    if (!deleting) {
                        return;
                    }
                    setWorking(true);
                    router.delete(
                        destroyAllocation.url({
                            node: node.id,
                            allocation: deleting.id,
                        }),
                        {
                            preserveScroll: true,
                            onSuccess: () => {
                                toast.success('Allocation deleted');
                                setDeleting(null);
                            },
                            onFinish: () => setWorking(false),
                        },
                    );
                }}
            />
            <ConfirmDeleteDialog
                open={confirmBulk}
                onOpenChange={setConfirmBulk}
                title={`Delete ${selected.size} ${selected.size === 1 ? 'allocation' : 'allocations'}?`}
                description="The selected allocations are removed from this node."
                loading={working}
                onConfirm={() => {
                    setWorking(true);
                    router.delete(bulkDestroyAllocations.url(node.id), {
                        data: { ids: Array.from(selected) },
                        preserveScroll: true,
                        onSuccess: () => {
                            toast.success(
                                `${selected.size} ${selected.size === 1 ? 'allocation' : 'allocations'} deleted`,
                            );
                            setSelected(new Set());
                            setConfirmBulk(false);
                        },
                        onFinish: () => setWorking(false),
                    });
                }}
            />
        </div>
    );
}
