import { Head, router, useForm } from '@inertiajs/react';
import {
    AlertTriangle,
    BarChart3,
    Bell,
    CheckCircle,
    Info,
    Megaphone,
    PlugZap,
    Send,
    ShieldAlert,
    Sparkles,
    TriangleAlert,
    X,
} from 'lucide-react';
import { useRef, useState } from 'react';
import type { ReactNode } from 'react';
import {
    type AnnouncementType,
    typeConfig,
} from '@/components/announcement-banner';
import Heading from '@/components/heading';
import InputError from '@/components/input-error';
import { Button } from '@/components/ui/button';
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
import { Spinner } from '@/components/ui/spinner';
import { Switch } from '@/components/ui/switch';
import { toast } from '@/components/ui/sonner';
import { LayoutPicker } from '@/components/admin/layout-picker';
import type { PanelLayout } from '@/components/admin/layout-picker';
import { cn } from '@/lib/utils';
import AdminLayout from '@/layouts/admin/layout';
import AppLayout from '@/layouts/app-layout';
import {
    index as adminSettings,
    testMail,
    update,
} from '@/routes/admin/settings';
import {
    test as testBackups,
    update as updateBackups,
} from '@/routes/admin/settings/backups';
import type { BreadcrumbItem } from '@/types';

const announcementIconOptions = [
    {
        description: 'General updates and broad notices.',
        icon: Megaphone,
        label: 'Megaphone',
        value: 'megaphone',
    },
    {
        description: 'Routine notifications and softer callouts.',
        icon: Bell,
        label: 'Bell',
        value: 'bell',
    },
    {
        description: 'Neutral informational messages.',
        icon: Info,
        label: 'Info',
        value: 'info',
    },
    {
        description: 'Warnings and important interruptions.',
        icon: TriangleAlert,
        label: 'Alert',
        value: 'triangle-alert',
    },
    {
        description: 'Launches, highlights, and upbeat announcements.',
        icon: Sparkles,
        label: 'Sparkles',
        value: 'sparkles',
    },
] as const;

type AnnouncementIcon = (typeof announcementIconOptions)[number]['value'];

type SftpIpMode = 'node_host' | 'allocation_ip';

type ThemeOption = {
    id: string;
    name: string;
    description: string;
    swatches: string[];
};

type Props = {
    themes: ThemeOption[];
    settings: {
        app_name: string;
        announcement: string;
        announcement_enabled: boolean;
        announcement_type: AnnouncementType;
        announcement_dismissable: boolean;
        announcement_icon: AnnouncementIcon;
        telemetry_enabled: boolean;
        allocations_enabled: boolean;
        allocations_limit: number;
        layout: PanelLayout;
        sftp_ip_mode: SftpIpMode;
        theme: string;
        two_factor_requirement: TwoFactorRequirement;
    };
    mail: MailSummary;
    backups: BackupSummary;
};

type BackupSummary = {
    driver: 'local' | 's3';
    s3: {
        endpoint: string;
        region: string;
        bucket: string;
        prefix: string;
        access_key: string;
        has_secret_key: boolean;
        path_style: boolean;
    };
};

type TwoFactorRequirement = 'none' | 'admins' | 'all';

type MailSummary = {
    mailer: string;
    delivers: boolean;
    from_address: string;
    from_name: string | null;
    smtp: {
        host: string;
        port: number;
        security: string;
        username: string | null;
        password_set: boolean;
        verify_peer: boolean;
    } | null;
};

type SettingsFormData = {
    app_name: string;
    announcement: string;
    announcement_enabled: boolean;
    announcement_type: AnnouncementType;
    announcement_dismissable: boolean;
    announcement_icon: AnnouncementIcon;
    telemetry_enabled: boolean;
    allocations_enabled: boolean;
    allocations_limit: number;
    layout: PanelLayout;
    sftp_ip_mode: SftpIpMode;
    theme: string;
    two_factor_requirement: TwoFactorRequirement;
};

const breadcrumbs: BreadcrumbItem[] = [
    { title: 'Admin', href: '/admin' },
    { title: 'Settings', href: adminSettings.url() },
];

const pageTabs: Tab[] = [
    { id: 'general', label: 'General' },
    { id: 'announcement', label: 'Announcement' },
    { id: 'telemetry', label: 'Telemetry' },
    { id: 'features', label: 'Features' },
    { id: 'security', label: 'Security' },
    { id: 'mail', label: 'Mail' },
    { id: 'backups', label: 'Backups' },
    { id: 'themes', label: 'Themes' },
    { id: 'layout', label: 'Layout' },
];

const twoFactorOptions: Tab[] = [
    { id: 'none', label: 'Optional' },
    { id: 'admins', label: 'Administrators' },
    { id: 'all', label: 'Everyone' },
];

const twoFactorDescriptions: Record<TwoFactorRequirement, string> = {
    none: 'Users choose for themselves whether to use two-factor authentication.',
    admins: 'Administrators must set up two-factor authentication before they can use the panel, and can not turn it off.',
    all: 'Every account must set up two-factor authentication before it can use the panel, and can not turn it off.',
};

function MailTab({ mail }: { mail: MailSummary }) {
    const [sending, setSending] = useState(false);
    const rows: { label: string; value: ReactNode }[] = [
        { label: 'Mailer', value: mail.mailer },
        {
            label: 'From',
            value: mail.from_name
                ? `${mail.from_name} <${mail.from_address}>`
                : mail.from_address,
        },
        ...(mail.smtp
            ? [
                  {
                      label: 'SMTP server',
                      value: `${mail.smtp.host}:${mail.smtp.port}`,
                  },
                  { label: 'Encryption', value: mail.smtp.security },
                  {
                      label: 'Username',
                      value: mail.smtp.username ?? 'None (no login)',
                  },
                  {
                      label: 'Password',
                      value: mail.smtp.password_set ? 'Set' : 'Not set',
                  },
                  {
                      label: 'Certificate check',
                      value: mail.smtp.verify_peer ? 'On' : 'Off',
                  },
              ]
            : []),
    ];

    return (
        <div className="space-y-4">
            {!mail.delivers && (
                <div className="flex items-start gap-3 rounded-lg border border-amber-500/40 bg-amber-500/10 px-4 py-3 text-sm text-amber-800 dark:text-amber-300">
                    <AlertTriangle className="mt-0.5 size-4 shrink-0" />
                    <p>
                        The <code className="font-mono">{mail.mailer}</code>{' '}
                        mailer only writes email to the log, so password resets
                        and verification links never reach users. Set{' '}
                        <code className="font-mono">MAIL_MAILER</code> to send
                        them.
                    </p>
                </div>
            )}

            <div className="rounded-md bg-sidebar p-1">
                <div className="rounded-md border border-sidebar-accent bg-background p-6">
                    <div className="flex items-start justify-between gap-4">
                        <Heading
                            variant="small"
                            title="Outgoing mail"
                            description="Read from the MAIL_* variables in the panel's .env file. Change them there and restart the panel."
                        />
                        <Button
                            type="button"
                            variant="outline"
                            disabled={sending}
                            onClick={() =>
                                router.post(
                                    testMail.url(),
                                    {},
                                    {
                                        preserveScroll: true,
                                        onStart: () => setSending(true),
                                        onFinish: () => setSending(false),
                                        onError: (errors) =>
                                            Object.values(errors).forEach(
                                                (message) =>
                                                    toast.error(message),
                                            ),
                                    },
                                )
                            }
                        >
                            {sending ? <Spinner /> : <Send />}
                            Send test email
                        </Button>
                    </div>

                    <dl className="mt-6 max-w-xl divide-y divide-border/60">
                        {rows.map((row) => (
                            <div
                                key={row.label}
                                className="flex items-center justify-between gap-4 py-2.5"
                            >
                                <dt className="text-sm text-muted-foreground">
                                    {row.label}
                                </dt>
                                <dd className="truncate font-mono text-sm text-foreground">
                                    {row.value}
                                </dd>
                            </div>
                        ))}
                    </dl>
                    <p className="mt-4 text-xs text-muted-foreground">
                        The test email goes to your own address.
                    </p>
                </div>
            </div>
        </div>
    );
}

const backupDriverOptions: Tab[] = [
    { id: 'local', label: 'On the node' },
    { id: 's3', label: 'S3 storage' },
];

function BackupsTab({ backups }: { backups: BackupSummary }) {
    const [testing, setTesting] = useState(false);
    const form = useForm({
        driver: backups.driver,
        endpoint: backups.s3.endpoint,
        region: backups.s3.region,
        bucket: backups.s3.bucket,
        prefix: backups.s3.prefix,
        access_key: backups.s3.access_key,
        secret_key: '',
        path_style: backups.s3.path_style,
    });
    const showErrors = (errors: Record<string, string>) =>
        Object.values(errors).forEach((message) => toast.error(message));
    const field = (
        key: 'endpoint' | 'region' | 'bucket' | 'prefix' | 'access_key',
        label: string,
        placeholder: string,
        hint?: string,
    ) => (
        <div className="grid gap-2">
            <Label htmlFor={`backup-${key}`}>{label}</Label>
            <Input
                id={`backup-${key}`}
                value={form.data[key]}
                onChange={(event) => form.setData(key, event.target.value)}
                placeholder={placeholder}
                autoComplete="off"
            />
            {hint && <p className="text-xs text-muted-foreground">{hint}</p>}
            <InputError message={form.errors[key]} />
        </div>
    );

    return (
        <form
            className="space-y-4"
            onSubmit={(event) => {
                event.preventDefault();
                form.patch(updateBackups.url(), {
                    preserveScroll: true,
                    onSuccess: () => {
                        form.setData('secret_key', '');
                        form.setDefaults();
                    },
                    onError: showErrors,
                });
            }}
        >
            <div className="rounded-md bg-sidebar p-1">
                <div className="rounded-md border border-sidebar-accent bg-background p-6">
                    <Heading
                        variant="small"
                        title="Backup storage"
                        description="Where new backups are kept. Existing backups stay where they were made."
                    />
                    <div className="mt-4">
                        <SlidingTabs
                            tabs={backupDriverOptions}
                            active={form.data.driver}
                            onChange={(driver) =>
                                form.setData(
                                    'driver',
                                    driver as BackupSummary['driver'],
                                )
                            }
                        />
                    </div>
                    <p className="mt-3 text-sm text-muted-foreground">
                        {form.data.driver === 'local'
                            ? "Archives stay on the server's node. They are lost if the node's disk is."
                            : 'Nodes upload each archive straight to the bucket in parts, through links the panel signs. Credentials never leave the panel.'}
                    </p>
                </div>
            </div>

            {form.data.driver === 's3' && (
                <div className="rounded-md bg-sidebar p-1">
                    <div className="rounded-md border border-sidebar-accent bg-background p-6">
                        <div className="flex items-start justify-between gap-4">
                            <Heading
                                variant="small"
                                title="S3 bucket"
                                description="Any S3-compatible storage: AWS, Cloudflare R2, Backblaze B2, MinIO, Wasabi and others."
                            />
                            <Button
                                type="button"
                                variant="outline"
                                disabled={testing || form.isDirty}
                                title={
                                    form.isDirty
                                        ? 'Save your changes first'
                                        : undefined
                                }
                                onClick={() =>
                                    router.post(
                                        testBackups.url(),
                                        {},
                                        {
                                            preserveScroll: true,
                                            onStart: () => setTesting(true),
                                            onFinish: () => setTesting(false),
                                            onError: showErrors,
                                        },
                                    )
                                }
                            >
                                {testing ? <Spinner /> : <PlugZap />}
                                Test connection
                            </Button>
                        </div>
                        <div className="mt-6 grid max-w-2xl gap-4 sm:grid-cols-2">
                            <div className="sm:col-span-2">
                                {field(
                                    'endpoint',
                                    'Endpoint',
                                    'https://s3.eu-central-1.amazonaws.com',
                                )}
                            </div>
                            {field('bucket', 'Bucket', 'skyport-backups')}
                            {field('region', 'Region', 'us-east-1')}
                            {field('access_key', 'Access key ID', 'AKIA…')}
                            <div className="grid gap-2">
                                <Label htmlFor="backup-secret_key">
                                    Secret access key
                                </Label>
                                <Input
                                    id="backup-secret_key"
                                    type="password"
                                    value={form.data.secret_key}
                                    onChange={(event) =>
                                        form.setData(
                                            'secret_key',
                                            event.target.value,
                                        )
                                    }
                                    placeholder={
                                        backups.s3.has_secret_key
                                            ? 'Saved — leave empty to keep it'
                                            : ''
                                    }
                                    autoComplete="new-password"
                                />
                                <InputError message={form.errors.secret_key} />
                            </div>
                            <div className="sm:col-span-2">
                                {field(
                                    'prefix',
                                    'Key prefix',
                                    'Optional',
                                    'Archives are stored as <prefix>/servers/<server id>/<backup uuid>.tar.gz.',
                                )}
                            </div>
                            <div className="flex items-start justify-between gap-4 rounded-lg border border-border/70 px-3 py-2.5 sm:col-span-2">
                                <div>
                                    <Label htmlFor="backup-path-style">
                                        Path-style URLs
                                    </Label>
                                    <p className="text-xs text-muted-foreground">
                                        Put the bucket in the path instead of
                                        the host name. MinIO and some other
                                        self-hosted storage need this.
                                    </p>
                                </div>
                                <Switch
                                    id="backup-path-style"
                                    checked={form.data.path_style}
                                    onCheckedChange={(checked) =>
                                        form.setData('path_style', checked)
                                    }
                                />
                            </div>
                        </div>
                    </div>
                </div>
            )}

            <div className="flex justify-end">
                <Button
                    type="submit"
                    disabled={form.processing || !form.isDirty}
                >
                    {form.processing && <Spinner />}
                    Save backup settings
                </Button>
            </div>
        </form>
    );
}

const sftpIpModeOptions: Tab[] = [
    { id: 'node_host', label: 'Node host' },
    { id: 'allocation_ip', label: 'Allocation IP' },
];

const typeIcons: Record<AnnouncementType, typeof Info> = {
    success: CheckCircle,
    warning: AlertTriangle,
    alert: ShieldAlert,
    update: Megaphone,
    information: Info,
};

function AnnouncementPreview({
    type,
    icon,
    message,
    dismissable,
}: {
    type: AnnouncementType;
    icon: AnnouncementIcon;
    message: string;
    dismissable: boolean;
}) {
    const config = typeConfig[type];
    const Icon =
        announcementIconOptions.find((option) => option.value === icon)?.icon ??
        config.icon;

    if (!message) {
        return (
            <div className="rounded-xl border border-dashed border-sidebar-border/70 px-4 py-6 text-center text-xs text-muted-foreground dark:border-sidebar-border">
                Enter a message to see a preview
            </div>
        );
    }

    return (
        <div className="relative overflow-hidden rounded-xl border border-white/8">
            <div
                className={cn(
                    'pointer-events-none absolute inset-0',
                    config.bg,
                )}
            />
            <PlaceholderPattern
                patternSize={7}
                className={cn(
                    'pointer-events-none absolute inset-0 opacity-[0.15]',
                    config.stroke,
                )}
            />
            <div
                className={cn(
                    'relative z-10 flex items-center gap-3 px-4 py-3',
                    config.text,
                )}
            >
                <Icon className="h-4 w-4 shrink-0 opacity-80" />
                <span className="flex-1 text-sm font-medium">{message}</span>
                {dismissable && (
                    <span className="shrink-0 rounded-md p-0.5 opacity-60">
                        <X className="h-3.5 w-3.5" />
                    </span>
                )}
            </div>
        </div>
    );
}

export default function Settings({
    settings,
    themes,
    mail,
    backups,
}: Props) {
    const [tab, setTab] = useState('general');
    const form = useForm<SettingsFormData>({
        app_name: settings.app_name,
        announcement: settings.announcement,
        announcement_enabled: settings.announcement_enabled,
        announcement_type: settings.announcement_type,
        announcement_dismissable: settings.announcement_dismissable,
        announcement_icon: settings.announcement_icon,
        telemetry_enabled: settings.telemetry_enabled,
        allocations_enabled: settings.allocations_enabled,
        allocations_limit: settings.allocations_limit,
        layout: settings.layout,
        sftp_ip_mode: settings.sftp_ip_mode,
        theme: settings.theme,
        two_factor_requirement: settings.two_factor_requirement,
    });
    const minimumMs = 500;
    const submitStart = useRef(0);
    const [submitting, setSubmitting] = useState(false);

    const submit = (event: React.FormEvent<HTMLFormElement>) => {
        event.preventDefault();

        form.patch(update.url(), {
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
                form.setDefaults();
                toast.success('Settings updated');
            },
            onError: (errors) => {
                Object.values(errors).forEach((message) => {
                    toast.error(message);
                });
            },
        });
    };

    return (
        <AppLayout breadcrumbs={breadcrumbs}>
            <Head title="Admin — Settings" />

            <AdminLayout
                title="Settings"
                description="Manage general system settings for the panel."
            >
                <div className="space-y-6">
                    <SlidingTabs
                        tabs={pageTabs}
                        active={tab}
                        onChange={setTab}
                    />

                    <form onSubmit={submit}>
                        {tab === 'general' && (
                            <div className="space-y-4">
                                <div className="rounded-md bg-sidebar p-1">
                                    <div className="rounded-md border border-sidebar-accent bg-background p-6">
                                        <Heading
                                            variant="small"
                                            title="Branding"
                                            description="Configure how the panel appears to users."
                                        />

                                        <div className="mt-6 max-w-md space-y-4">
                                            <div className="grid gap-2">
                                                <Label htmlFor="app-name">
                                                    Application name
                                                </Label>
                                                <Input
                                                    id="app-name"
                                                    value={form.data.app_name}
                                                    onChange={(event) =>
                                                        form.setData(
                                                            'app_name',
                                                            event.target.value,
                                                        )
                                                    }
                                                    placeholder="Skyport"
                                                    required
                                                />
                                                <InputError
                                                    message={
                                                        form.errors.app_name
                                                    }
                                                />
                                            </div>
                                        </div>
                                    </div>
                                </div>

                                <div className="rounded-md bg-sidebar p-1">
                                    <div className="rounded-md border border-sidebar-accent bg-background p-6">
                                        <Heading
                                            variant="small"
                                            title="SFTP IP Mode"
                                            description="Controls which IP is shown in SFTP connection details across server pages."
                                        />

                                        <div className="mt-6 max-w-md space-y-3">
                                            <SlidingTabs
                                                tabs={sftpIpModeOptions}
                                                active={form.data.sftp_ip_mode}
                                                onChange={(value) =>
                                                    form.setData(
                                                        'sftp_ip_mode',
                                                        value as SftpIpMode,
                                                    )
                                                }
                                            />
                                            <InputError
                                                message={
                                                    form.errors.sftp_ip_mode
                                                }
                                            />
                                            <div className="space-y-1 text-xs text-muted-foreground">
                                                <p>
                                                    <span className="font-medium text-foreground">
                                                        Node host:
                                                    </span>{' '}
                                                    uses{' '}
                                                    <code className="rounded bg-muted px-1 py-0.5 text-[11px]">
                                                        sftp_details.ip
                                                    </code>{' '}
                                                    from the Skyport node.
                                                </p>
                                                <p>
                                                    <span className="font-medium text-foreground">
                                                        Allocation IP:
                                                    </span>{' '}
                                                    uses the server primary
                                                    allocation IP, useful behind
                                                    a proxy.
                                                </p>
                                            </div>
                                        </div>
                                    </div>
                                </div>

                                <div className="flex items-center gap-4">
                                    <Button
                                        type="submit"
                                        disabled={
                                            submitting ||
                                            form.processing ||
                                            !form.isDirty
                                        }
                                    >
                                        {(submitting || form.processing) && (
                                            <Spinner />
                                        )}
                                        Save
                                    </Button>
                                </div>
                            </div>
                        )}

                        {tab === 'announcement' && (
                            <div className="space-y-4">
                                <div className="rounded-md bg-sidebar p-1">
                                    <div className="rounded-md border border-sidebar-accent bg-background p-6">
                                        <div className="flex items-center justify-between">
                                            <Heading
                                                variant="small"
                                                title="Announcement"
                                                description="Show a banner to all users across the panel."
                                            />
                                            <Switch
                                                checked={
                                                    form.data
                                                        .announcement_enabled
                                                }
                                                onCheckedChange={(checked) =>
                                                    form.setData(
                                                        'announcement_enabled',
                                                        checked,
                                                    )
                                                }
                                            />
                                        </div>

                                        <div className="mt-6 space-y-4">
                                            <div className="grid gap-2">
                                                <Label>Banner style</Label>
                                                <Select
                                                    value={
                                                        form.data
                                                            .announcement_type
                                                    }
                                                    onValueChange={(value) =>
                                                        form.setData(
                                                            'announcement_type',
                                                            value as AnnouncementType,
                                                        )
                                                    }
                                                >
                                                    <SelectTrigger>
                                                        <SelectValue />
                                                    </SelectTrigger>
                                                    <SelectContent>
                                                        {Object.entries(
                                                            typeIcons,
                                                        ).map(([key, Icon]) => (
                                                            <SelectItem
                                                                key={key}
                                                                value={key}
                                                            >
                                                                <span className="flex items-center gap-2">
                                                                    <Icon className="h-3.5 w-3.5 text-muted-foreground" />
                                                                    {key
                                                                        .charAt(
                                                                            0,
                                                                        )
                                                                        .toUpperCase() +
                                                                        key.slice(
                                                                            1,
                                                                        )}
                                                                </span>
                                                            </SelectItem>
                                                        ))}
                                                    </SelectContent>
                                                </Select>
                                            </div>

                                            <div className="grid gap-2">
                                                <Label>Banner icon</Label>
                                                <Select
                                                    value={
                                                        form.data
                                                            .announcement_icon
                                                    }
                                                    onValueChange={(value) =>
                                                        form.setData(
                                                            'announcement_icon',
                                                            value as AnnouncementIcon,
                                                        )
                                                    }
                                                >
                                                    <SelectTrigger className="w-full">
                                                        {
                                                            announcementIconOptions.find(
                                                                (option) =>
                                                                    option.value ===
                                                                    form.data
                                                                        .announcement_icon,
                                                            )?.label
                                                        }
                                                    </SelectTrigger>
                                                    <SelectContent>
                                                        {announcementIconOptions.map(
                                                            (option) => {
                                                                const Icon =
                                                                    option.icon;

                                                                return (
                                                                    <SelectItem
                                                                        key={
                                                                            option.value
                                                                        }
                                                                        value={
                                                                            option.value
                                                                        }
                                                                    >
                                                                        <span className="flex items-center gap-2">
                                                                            <Icon className="h-4 w-4 text-muted-foreground" />
                                                                            <span>
                                                                                {
                                                                                    option.label
                                                                                }
                                                                            </span>
                                                                        </span>
                                                                    </SelectItem>
                                                                );
                                                            },
                                                        )}
                                                    </SelectContent>
                                                </Select>
                                                <InputError
                                                    message={
                                                        form.errors
                                                            .announcement_icon
                                                    }
                                                />
                                                <div className="overflow-hidden rounded-lg border border-border/70 bg-background">
                                                    <div className="flex items-center gap-3 px-3 py-2.5">
                                                        {announcementIconOptions.map(
                                                            (option) => {
                                                                const Icon =
                                                                    option.icon;

                                                                if (
                                                                    option.value !==
                                                                    form.data
                                                                        .announcement_icon
                                                                ) {
                                                                    return null;
                                                                }

                                                                return (
                                                                    <Icon
                                                                        key={
                                                                            option.value
                                                                        }
                                                                        className="h-4 w-4 shrink-0 text-muted-foreground"
                                                                    />
                                                                );
                                                            },
                                                        )}
                                                        <div className="min-w-0">
                                                            <p className="text-sm text-foreground">
                                                                {form.data
                                                                    .announcement ||
                                                                    'Announcement preview'}
                                                            </p>
                                                            <p className="text-xs text-muted-foreground">
                                                                {
                                                                    announcementIconOptions.find(
                                                                        (
                                                                            option,
                                                                        ) =>
                                                                            option.value ===
                                                                            form
                                                                                .data
                                                                                .announcement_icon,
                                                                    )
                                                                        ?.description
                                                                }
                                                            </p>
                                                        </div>
                                                    </div>
                                                </div>
                                            </div>

                                            <div className="grid gap-2">
                                                <Label htmlFor="announcement">
                                                    Message
                                                </Label>
                                                <textarea
                                                    id="announcement"
                                                    value={
                                                        form.data.announcement
                                                    }
                                                    onChange={(event) =>
                                                        form.setData(
                                                            'announcement',
                                                            event.target.value,
                                                        )
                                                    }
                                                    placeholder="Scheduled maintenance at x..."
                                                    rows={3}
                                                    className="border-input bg-background ring-offset-background placeholder:text-muted-foreground focus-visible:ring-ring flex w-full rounded-md border px-3 py-2 text-sm focus-visible:ring-2 focus-visible:ring-offset-2 focus-visible:outline-none disabled:cursor-not-allowed disabled:opacity-50"
                                                    maxLength={1000}
                                                />
                                                <InputError
                                                    message={
                                                        form.errors.announcement
                                                    }
                                                />
                                            </div>

                                            <div className="flex items-center justify-between">
                                                <div>
                                                    <Label>Dismissable</Label>
                                                    <p className="text-xs text-muted-foreground">
                                                        Allow users to hide the
                                                        announcement.
                                                    </p>
                                                </div>
                                                <Switch
                                                    checked={
                                                        form.data
                                                            .announcement_dismissable
                                                    }
                                                    onCheckedChange={(
                                                        checked,
                                                    ) =>
                                                        form.setData(
                                                            'announcement_dismissable',
                                                            checked,
                                                        )
                                                    }
                                                />
                                            </div>
                                        </div>
                                    </div>
                                </div>

                                <div className="rounded-md bg-sidebar p-1">
                                    <div className="rounded-md border border-sidebar-accent bg-background p-6">
                                        <span className="text-xs font-medium text-muted-foreground">
                                            Preview
                                        </span>
                                        <div className="mt-3">
                                            <AnnouncementPreview
                                                type={
                                                    form.data.announcement_type
                                                }
                                                icon={
                                                    form.data.announcement_icon
                                                }
                                                message={form.data.announcement}
                                                dismissable={
                                                    form.data
                                                        .announcement_dismissable
                                                }
                                            />
                                        </div>
                                    </div>
                                </div>

                                <div className="flex items-center gap-4">
                                    <Button
                                        type="submit"
                                        disabled={
                                            submitting ||
                                            form.processing ||
                                            !form.isDirty
                                        }
                                    >
                                        {(submitting || form.processing) && (
                                            <Spinner />
                                        )}
                                        Save
                                    </Button>
                                </div>
                            </div>
                        )}
                        {tab === 'telemetry' && (
                            <div className="space-y-4">
                                <div className="rounded-md bg-sidebar p-1">
                                    <div className="rounded-md border border-sidebar-accent bg-background p-6">
                                        <div className="flex items-center justify-between">
                                            <Heading
                                                variant="small"
                                                title="Anonymous telemetry"
                                                description="Help improve Skyport by sending anonymous usage data."
                                            />
                                            <Switch
                                                checked={
                                                    form.data.telemetry_enabled
                                                }
                                                onCheckedChange={(checked) =>
                                                    form.setData(
                                                        'telemetry_enabled',
                                                        checked,
                                                    )
                                                }
                                            />
                                        </div>

                                        <div className="mt-6 space-y-3">
                                            <div className="rounded-lg border border-border/70 bg-background p-4">
                                                <div className="flex items-start gap-3">
                                                    <BarChart3 className="mt-0.5 h-4 w-4 shrink-0 text-muted-foreground" />
                                                    <div className="space-y-2 text-sm text-muted-foreground">
                                                        <p>
                                                            When enabled,
                                                            Skyport sends the
                                                            following{' '}
                                                            <strong>
                                                                anonymous
                                                            </strong>{' '}
                                                            data once per day:
                                                        </p>
                                                        <ul className="list-disc space-y-1 pl-4">
                                                            <li>
                                                                An
                                                                install/download
                                                                count (reported
                                                                once during
                                                                installation)
                                                            </li>
                                                            <li>
                                                                Aggregated error
                                                                types and counts
                                                                (e.g. "database
                                                                timeout" × 3)
                                                            </li>
                                                            <li>
                                                                Panel version
                                                                and PHP version
                                                            </li>
                                                        </ul>
                                                        <p>
                                                            No personal data,
                                                            server names, IP
                                                            addresses, or user
                                                            information is ever
                                                            collected.
                                                        </p>
                                                    </div>
                                                </div>
                                            </div>
                                        </div>
                                    </div>
                                </div>

                                <div className="flex items-center gap-4">
                                    <Button
                                        type="submit"
                                        disabled={
                                            submitting ||
                                            form.processing ||
                                            !form.isDirty
                                        }
                                    >
                                        {(submitting || form.processing) && (
                                            <Spinner />
                                        )}
                                        Save
                                    </Button>
                                </div>
                            </div>
                        )}
                        {tab === 'features' && (
                            <div className="space-y-4">
                                <div className="rounded-md bg-sidebar p-1">
                                    <div className="rounded-md border border-sidebar-accent bg-background p-6">
                                        <div className="flex items-center justify-between">
                                            <Heading
                                                variant="small"
                                                title="Extra allocations"
                                                description="Allow users to create additional port allocations on their servers."
                                            />
                                            <Switch
                                                checked={
                                                    form.data
                                                        .allocations_enabled
                                                }
                                                onCheckedChange={(checked) =>
                                                    form.setData(
                                                        'allocations_enabled',
                                                        checked,
                                                    )
                                                }
                                            />
                                        </div>

                                        <div className="mt-6 max-w-md space-y-4">
                                            <div className="grid gap-2">
                                                <Label htmlFor="allocations-limit">
                                                    Maximum extra allocations
                                                    per server
                                                </Label>
                                                <Input
                                                    id="allocations-limit"
                                                    type="number"
                                                    min={0}
                                                    max={100}
                                                    value={
                                                        form.data
                                                            .allocations_limit
                                                    }
                                                    onChange={(event) =>
                                                        form.setData(
                                                            'allocations_limit',
                                                            parseInt(
                                                                event.target
                                                                    .value,
                                                            ) || 0,
                                                        )
                                                    }
                                                    disabled={
                                                        !form.data
                                                            .allocations_enabled
                                                    }
                                                />
                                                <InputError
                                                    message={
                                                        form.errors
                                                            .allocations_limit
                                                    }
                                                />
                                                <p className="text-xs text-muted-foreground">
                                                    This does not include the
                                                    primary allocation assigned
                                                    during server creation.
                                                </p>
                                            </div>
                                        </div>
                                    </div>
                                </div>

                                <div className="flex items-center gap-4">
                                    <Button
                                        type="submit"
                                        disabled={
                                            submitting ||
                                            form.processing ||
                                            !form.isDirty
                                        }
                                    >
                                        {(submitting || form.processing) && (
                                            <Spinner />
                                        )}
                                        Save
                                    </Button>
                                </div>
                            </div>
                        )}
                        {tab === 'layout' && (
                            <div className="space-y-4">
                                <div className="rounded-md bg-sidebar p-1">
                                    <div className="rounded-md border border-sidebar-accent bg-background p-6">
                                        <Heading
                                            variant="small"
                                            title="Panel layout"
                                            description="How navigation is laid out for everyone on the panel."
                                        />
                                        <div className="mt-6">
                                            <LayoutPicker
                                                value={form.data.layout}
                                                onChange={(layout) =>
                                                    form.setData(
                                                        'layout',
                                                        layout,
                                                    )
                                                }
                                            />
                                        </div>
                                    </div>
                                </div>

                                <div className="flex items-center gap-4">
                                    <Button
                                        type="submit"
                                        disabled={
                                            submitting ||
                                            form.processing ||
                                            !form.isDirty
                                        }
                                    >
                                        {(submitting || form.processing) && (
                                            <Spinner />
                                        )}
                                        Save
                                    </Button>
                                </div>
                            </div>
                        )}
                        {tab === 'security' && (
                            <div className="space-y-4">
                                <div className="rounded-md bg-sidebar p-1">
                                    <div className="rounded-md border border-sidebar-accent bg-background p-6">
                                        <Heading
                                            variant="small"
                                            title="Require two-factor authentication"
                                            description="Accounts the requirement covers are sent to their security settings until they set up an authenticator app. Passkeys don't count, as they replace the password rather than adding a second step."
                                        />

                                        <div className="mt-6 max-w-md space-y-3">
                                            <SlidingTabs
                                                tabs={twoFactorOptions}
                                                active={
                                                    form.data
                                                        .two_factor_requirement
                                                }
                                                onChange={(value) =>
                                                    form.setData(
                                                        'two_factor_requirement',
                                                        value as TwoFactorRequirement,
                                                    )
                                                }
                                            />
                                            <InputError
                                                message={
                                                    form.errors
                                                        .two_factor_requirement
                                                }
                                            />
                                            <p className="text-xs text-muted-foreground">
                                                {
                                                    twoFactorDescriptions[
                                                        form.data
                                                            .two_factor_requirement
                                                    ]
                                                }
                                            </p>
                                        </div>
                                    </div>
                                </div>

                                <div className="flex items-center gap-4">
                                    <Button
                                        type="submit"
                                        disabled={
                                            submitting ||
                                            form.processing ||
                                            !form.isDirty
                                        }
                                    >
                                        {(submitting || form.processing) && (
                                            <Spinner />
                                        )}
                                        Save
                                    </Button>
                                </div>
                            </div>
                        )}
                    </form>

                    {tab === 'mail' && <MailTab mail={mail} />}

                    {tab === 'backups' && <BackupsTab backups={backups} />}

                    {tab === 'themes' && (
                        <div className="space-y-4">
                            <div className="rounded-md bg-sidebar p-1">
                                <div className="rounded-md border border-sidebar-accent bg-background p-6">
                                    <Heading
                                        variant="small"
                                        title="Theme"
                                        description="Choose a visual theme for the panel. Custom themes can be added to storage/themes/."
                                    />

                                    <div className="mt-6 grid grid-cols-3 gap-3 sm:grid-cols-4 lg:grid-cols-6">
                                        {themes.map((theme) => (
                                            <button
                                                key={theme.id}
                                                type="button"
                                                onClick={() => {
                                                    router.patch(
                                                        update.url(),
                                                        {
                                                            ...form.data,
                                                            theme: theme.id,
                                                        },
                                                        {
                                                            preserveScroll: true,
                                                            onSuccess: () => {
                                                                toast.success(
                                                                    `Theme changed to ${theme.name}`,
                                                                );
                                                            },
                                                        },
                                                    );
                                                }}
                                                className={`group relative overflow-hidden rounded-lg border-2 transition-all ${
                                                    settings.theme === theme.id
                                                        ? 'border-brand ring-2 ring-brand/20'
                                                        : 'border-border/70 hover:border-border'
                                                }`}
                                            >
                                                <div
                                                    className="aspect-[4/3] w-full"
                                                    style={{
                                                        backgroundColor:
                                                            theme.swatches[1] ??
                                                            '#1a1a1a',
                                                    }}
                                                >
                                                    <div className="flex h-full items-end justify-end gap-1 p-2">
                                                        {theme.swatches.map(
                                                            (color, i) => (
                                                                <div
                                                                    key={i}
                                                                    className="h-3 w-3 rounded-sm ring-1 ring-white/10"
                                                                    style={{
                                                                        backgroundColor:
                                                                            color,
                                                                    }}
                                                                />
                                                            ),
                                                        )}
                                                    </div>
                                                </div>
                                                <div className="px-2 py-1.5">
                                                    <p className="text-xs font-medium text-foreground">
                                                        {theme.name}
                                                    </p>
                                                </div>
                                            </button>
                                        ))}
                                    </div>
                                </div>
                            </div>
                        </div>
                    )}
                </div>
            </AdminLayout>
        </AppLayout>
    );
}
