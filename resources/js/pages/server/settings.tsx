import { Head, router, useForm, usePage } from '@inertiajs/react';
import {
    show,
    updateGeneral,
    updateStartup,
} from '@/actions/App/Http/Controllers/Client/ServerSettingsController';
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
import Heading from '@/components/heading';
import { Button } from '@/components/ui/button';
import { Input } from '@/components/ui/input';
import { Label } from '@/components/ui/label';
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
import { toast } from '@/components/ui/sonner';
import {
    Tooltip,
    TooltipContent,
    TooltipTrigger,
} from '@/components/ui/tooltip';
import AppLayout from '@/layouts/app-layout';
import { hasServerPermission } from '@/lib/server-permissions';
import { home } from '@/routes';
import {
    power as powerServer,
    console as serverConsole,
} from '@/routes/client/servers';
import type { BreadcrumbItem } from '@/types';
import { Copy } from 'lucide-react';
import { useMemo, useRef, useState } from 'react';

type StartupVariable = {
    env_variable: string;
    name: string;
    description: string;
    default_value: string;
    value: string;
    rules: string;
    editable: boolean;
};

type DockerImageOption = {
    image: string;
    label: string;
};

type Props = {
    server: {
        cargo: {
            docker_images: DockerImageOption[];
            id: number;
            name: string;
        };
        docker_image: string | null;
        startup_command: string;
        startup_command_override: string | null;
        variables: StartupVariable[];
        docker_image_override: string | null;
        effective_docker_image: string | null;
        effective_docker_image_label: string | null;
        id: number;
        name: string;
        status: string;
        sftp: {
            host: string;
            port: number;
        };
    };
};

type GeneralFormData = {
    name: string;
};

type StartupFormData = {
    docker_image: string;
    variables: Record<string, string>;
};

const pageTabs: Tab[] = [
    { id: 'general', label: 'General' },
    { id: 'startup', label: 'Startup' },
    { id: 'sftp', label: 'SFTP' },
];

function csrfToken(): string {
    return (
        document
            .querySelector('meta[name="csrf-token"]')
            ?.getAttribute('content') ?? ''
    );
}

function SettingsPanel({ children }: { children: React.ReactNode }) {
    return (
        <div className="rounded-md bg-sidebar p-1">
            <div className="rounded-md border border-sidebar-accent bg-background p-6">
                {children}
            </div>
        </div>
    );
}

export default function ServerSettings({ server }: Props) {
    const { serverAccess } = usePage().props;
    const canRename = hasServerPermission(serverAccess, 'settings.rename');
    const canChangeStartup = hasServerPermission(
        serverAccess,
        'settings.startup',
    );
    const canReinstall = hasServerPermission(serverAccess, 'control.reinstall');
    const [confirmingReinstall, setConfirmingReinstall] = useState(false);
    const [confirmingRerunInstaller, setConfirmingRerunInstaller] =
        useState(false);
    const [reinstalling, setReinstalling] = useState(false);
    const [tab, setTab] = useState<Tab['id']>('general');
    const minimumMs = 500;
    const generalSubmitStart = useRef(0);
    const startupSubmitStart = useRef(0);
    const [savingGeneral, setSavingGeneral] = useState(false);
    const [savingStartup, setSavingStartup] = useState(false);
    const generalForm = useForm<GeneralFormData>({
        name: server.name,
    });
    const startupForm = useForm<StartupFormData>({
        docker_image:
            server.docker_image ?? server.effective_docker_image ?? '',
        variables: Object.fromEntries(
            server.variables
                .filter((variable) => variable.editable)
                .map((variable) => [variable.env_variable, variable.value]),
        ),
    });
    const dockerImageOptions = server.cargo.docker_images;
    const selectedDockerImage = useMemo(
        () =>
            dockerImageOptions.find(
                (option) => option.image === startupForm.data.docker_image,
            ) ?? null,
        [dockerImageOptions, startupForm.data.docker_image],
    );
    const breadcrumbs: BreadcrumbItem[] = [
        {
            title: 'Home',
            href: home(),
        },
        {
            title: server.name,
            href: serverConsole(server.id),
        },
        {
            title: 'Settings',
            href: show(server.id),
        },
    ];
    const startupDescription =
        server.status === 'offline' ||
        server.status === 'install_failed' ||
        server.status === 'pending'
            ? 'Changes apply the next time this server starts.'
            : 'Changes apply the next time this server restarts.';

    const reinstall = async (keepFiles = false) => {
        setReinstalling(true);

        try {
            const response = await fetch(powerServer.url(server.id), {
                method: 'POST',
                headers: {
                    Accept: 'application/json',
                    'Content-Type': 'application/json',
                    'X-CSRF-TOKEN': csrfToken(),
                    'X-Requested-With': 'XMLHttpRequest',
                },
                body: JSON.stringify({
                    signal: 'reinstall',
                    ...(keepFiles ? { keep_files: true } : {}),
                }),
            });
            const payload = (await response.json().catch(() => null)) as {
                message?: string;
            } | null;

            if (!response.ok) {
                throw new Error(
                    payload?.message ||
                        (keepFiles
                            ? 'The installer could not be started.'
                            : 'The reinstall could not be started.'),
                );
            }

            setConfirmingReinstall(false);
            setConfirmingRerunInstaller(false);
            toast.success(
                keepFiles ? 'Installer re-run started.' : 'Reinstall started.',
            );
            router.visit(serverConsole(server.id));
        } catch (error) {
            toast.error(
                error instanceof Error
                    ? error.message
                    : keepFiles
                      ? 'The installer could not be started.'
                      : 'The reinstall could not be started.',
            );
        } finally {
            setReinstalling(false);
        }
    };

    const submitGeneral = (event: React.FormEvent<HTMLFormElement>) => {
        event.preventDefault();

        generalForm.patch(updateGeneral.url(server.id), {
            preserveScroll: true,
            onStart: () => {
                generalSubmitStart.current = Date.now();
                setSavingGeneral(true);
            },
            onFinish: () => {
                const remaining =
                    minimumMs - (Date.now() - generalSubmitStart.current);
                setTimeout(
                    () => setSavingGeneral(false),
                    Math.max(0, remaining),
                );
            },
            onSuccess: () => {
                generalForm.setDefaults();
                toast.success('Server settings updated');
            },
            onError: (errors) => {
                Object.values(errors).forEach((message) => {
                    toast.error(message);
                });
            },
        });
    };

    const submitStartup = (event: React.FormEvent<HTMLFormElement>) => {
        event.preventDefault();

        startupForm.patch(updateStartup.url(server.id), {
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
            onSuccess: () => {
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
        <AppLayout breadcrumbs={breadcrumbs}>
            <Head title={`${server.name} — Settings`} />

            <div className="px-4 py-6">
                <Heading
                    title="Settings"
                    description="Manage this server's general details and runtime startup configuration."
                />

                <div className="space-y-6">
                    <SlidingTabs
                        tabs={pageTabs}
                        active={tab}
                        onChange={setTab}
                    />

                    {tab === 'general' ? (
                        <form onSubmit={submitGeneral}>
                            <SettingsPanel>
                                <Heading
                                    variant="small"
                                    title="General"
                                    description="Change your server's name."
                                />

                                <div className="mt-6 max-w-xl space-y-4">
                                    <div className="grid gap-2">
                                        <Label htmlFor="server-name">
                                            Server name
                                        </Label>
                                        <Input
                                            id="server-name"
                                            value={generalForm.data.name}
                                            onChange={(event) =>
                                                generalForm.setData(
                                                    'name',
                                                    event.target.value,
                                                )
                                            }
                                            placeholder="Alpha"
                                            disabled={!canRename}
                                            required
                                        />
                                        <InputError
                                            message={generalForm.errors.name}
                                        />
                                    </div>

                                    {canRename ? (
                                        <div className="flex items-center gap-4">
                                            <Button
                                                type="submit"
                                                disabled={
                                                    savingGeneral ||
                                                    generalForm.processing ||
                                                    !generalForm.isDirty
                                                }
                                            >
                                                {(savingGeneral ||
                                                    generalForm.processing) && (
                                                    <Spinner />
                                                )}
                                                Save general settings
                                            </Button>
                                        </div>
                                    ) : null}
                                </div>
                            </SettingsPanel>
                        </form>
                    ) : null}

                    {tab === 'general' && canReinstall ? (
                        <SettingsPanel>
                            <Heading
                                variant="small"
                                title="Reinstall server"
                                description="Re-run the install script while keeping your existing files, or wipe all files and reinstall from scratch."
                            />
                            <div className="mt-6 flex flex-wrap gap-3">
                                <Button
                                    variant="outline"
                                    onClick={() =>
                                        setConfirmingRerunInstaller(true)
                                    }
                                >
                                    Re-run installer (keep files)
                                </Button>
                                <Button
                                    variant="destructive"
                                    onClick={() => setConfirmingReinstall(true)}
                                >
                                    Reinstall server
                                </Button>
                            </div>
                        </SettingsPanel>
                    ) : null}

                    {tab === 'startup' ? (
                        <form onSubmit={submitStartup}>
                            <SettingsPanel>
                                <Heading
                                    variant="small"
                                    title="Startup"
                                    description={startupDescription}
                                />

                                <div className="mt-6 max-w-2xl space-y-4">
                                    <div className="grid gap-2">
                                        <Label>Startup command</Label>
                                        <code className="rounded-md border border-border/70 bg-muted/30 px-3 py-2 text-xs text-muted-foreground">
                                            {server.startup_command}
                                        </code>
                                        {server.startup_command_override && (
                                            <p className="text-xs text-amber-500">
                                                This command was manually set by
                                                an administrator.
                                            </p>
                                        )}
                                    </div>

                                    <div className="grid gap-2">
                                        <Label htmlFor="docker-image">
                                            Docker image
                                        </Label>
                                        {server.docker_image_override && (
                                            <p className="text-xs text-amber-500">
                                                The Docker image has been locked
                                                by an administrator to:{' '}
                                                <code className="font-medium">
                                                    {
                                                        server.docker_image_override
                                                    }
                                                </code>
                                            </p>
                                        )}
                                        <Select
                                            disabled={
                                                !canChangeStartup ||
                                                !!server.docker_image_override
                                            }
                                            value={
                                                startupForm.data.docker_image
                                            }
                                            onValueChange={(value) =>
                                                startupForm.setData(
                                                    'docker_image',
                                                    value,
                                                )
                                            }
                                        >
                                            <SelectTrigger
                                                id="docker-image"
                                                className="min-h-16 w-full py-3"
                                            >
                                                {selectedDockerImage ? (
                                                    <span className="flex min-w-0 flex-col items-start text-left">
                                                        <span className="font-medium text-foreground">
                                                            {
                                                                selectedDockerImage.label
                                                            }
                                                        </span>
                                                        <span className="break-all font-mono text-xs text-muted-foreground">
                                                            {
                                                                selectedDockerImage.image
                                                            }
                                                        </span>
                                                    </span>
                                                ) : (
                                                    <SelectValue placeholder="Choose a Docker image" />
                                                )}
                                            </SelectTrigger>
                                            <SelectContent>
                                                {dockerImageOptions.map(
                                                    (option) => (
                                                        <SelectItem
                                                            key={option.image}
                                                            value={option.image}
                                                        >
                                                            <span className="flex min-w-0 flex-col items-start gap-0.5">
                                                                <span className="font-medium text-foreground">
                                                                    {
                                                                        option.label
                                                                    }
                                                                </span>
                                                                <span className="break-all font-mono text-xs text-muted-foreground">
                                                                    {
                                                                        option.image
                                                                    }
                                                                </span>
                                                            </span>
                                                        </SelectItem>
                                                    ),
                                                )}
                                            </SelectContent>
                                        </Select>
                                        <InputError
                                            message={
                                                startupForm.errors.docker_image
                                            }
                                        />
                                    </div>

                                    {server.variables.map((variable) => (
                                        <div
                                            key={variable.env_variable}
                                            className="grid gap-2"
                                        >
                                            <Label
                                                htmlFor={`variable-${variable.env_variable}`}
                                            >
                                                {variable.name ||
                                                    variable.env_variable}
                                            </Label>
                                            <Input
                                                id={`variable-${variable.env_variable}`}
                                                value={
                                                    variable.editable
                                                        ? (startupForm.data
                                                              .variables[
                                                              variable
                                                                  .env_variable
                                                          ] ?? '')
                                                        : variable.value
                                                }
                                                onChange={(event) =>
                                                    startupForm.setData(
                                                        'variables',
                                                        {
                                                            ...startupForm.data
                                                                .variables,
                                                            [variable.env_variable]:
                                                                event.target
                                                                    .value,
                                                        },
                                                    )
                                                }
                                                placeholder={
                                                    variable.default_value
                                                }
                                                disabled={
                                                    !canChangeStartup ||
                                                    !variable.editable
                                                }
                                                className="font-mono"
                                            />
                                            <p className="text-xs text-muted-foreground">
                                                {variable.description
                                                    ? `${variable.description} `
                                                    : ''}
                                                <code>
                                                    {variable.env_variable}
                                                </code>
                                                {variable.editable
                                                    ? ''
                                                    : ' · Read only'}
                                            </p>
                                            <InputError
                                                message={
                                                    (
                                                        startupForm.errors as Record<
                                                            string,
                                                            string | undefined
                                                        >
                                                    )[
                                                        `variables.${variable.env_variable}`
                                                    ]
                                                }
                                            />
                                        </div>
                                    ))}

                                    {canChangeStartup ? (
                                        <div className="flex items-center gap-4">
                                            <Button
                                                type="submit"
                                                disabled={
                                                    savingStartup ||
                                                    startupForm.processing ||
                                                    !startupForm.isDirty
                                                }
                                            >
                                                {(savingStartup ||
                                                    startupForm.processing) && (
                                                    <Spinner />
                                                )}
                                                Save startup settings
                                            </Button>
                                        </div>
                                    ) : null}
                                </div>
                            </SettingsPanel>
                        </form>
                    ) : null}

                    {tab === 'sftp' ? <SftpTab server={server} /> : null}
                </div>
            </div>

            <AlertDialog
                open={confirmingRerunInstaller}
                onOpenChange={(open) => {
                    if (!open && !reinstalling) {
                        setConfirmingRerunInstaller(false);
                    }
                }}
            >
                <AlertDialogContent>
                    <AlertDialogHeader>
                        <AlertDialogTitle>{`Re-run installer for ${server.name}?`}</AlertDialogTitle>
                        <AlertDialogDescription>
                            Stops the server, keeps your existing files, and
                            runs the install script again (useful for
                            re-downloading the server jar).
                        </AlertDialogDescription>
                    </AlertDialogHeader>
                    <AlertDialogFooter>
                        <AlertDialogCancel disabled={reinstalling}>
                            Cancel
                        </AlertDialogCancel>
                        <AlertDialogAction
                            disabled={reinstalling}
                            onClick={(event) => {
                                event.preventDefault();
                                void reinstall(true);
                            }}
                        >
                            {reinstalling && <Spinner />}
                            Re-run installer
                        </AlertDialogAction>
                    </AlertDialogFooter>
                </AlertDialogContent>
            </AlertDialog>

            <AlertDialog
                open={confirmingReinstall}
                onOpenChange={(open) => {
                    if (!open && !reinstalling) {
                        setConfirmingReinstall(false);
                    }
                }}
            >
                <AlertDialogContent>
                    <AlertDialogHeader>
                        <AlertDialogTitle>{`Reinstall ${server.name}?`}</AlertDialogTitle>
                        <AlertDialogDescription>
                            All of this server's files are deleted and its
                            install script runs again. This can't be undone, so
                            take a backup first if you want to keep anything.
                        </AlertDialogDescription>
                    </AlertDialogHeader>
                    <AlertDialogFooter>
                        <AlertDialogCancel disabled={reinstalling}>
                            Cancel
                        </AlertDialogCancel>
                        <AlertDialogAction
                            disabled={reinstalling}
                            onClick={(event) => {
                                event.preventDefault();
                                void reinstall();
                            }}
                        >
                            {reinstalling && <Spinner />}
                            Reinstall server
                        </AlertDialogAction>
                    </AlertDialogFooter>
                </AlertDialogContent>
            </AlertDialog>
        </AppLayout>
    );
}

function copyToClipboard(text: string) {
    void navigator.clipboard.writeText(text).then(() => {
        toast.success('Copied to clipboard.');
    });
}

function SftpDetailRow({ label, value }: { label: string; value: string }) {
    return (
        <div className="flex items-center justify-between rounded-md bg-muted/20 px-4 py-3">
            <div>
                <p className="text-xs text-muted-foreground">{label}</p>
                <code className="text-sm font-medium text-foreground">
                    {value}
                </code>
            </div>
            <Tooltip>
                <TooltipTrigger asChild>
                    <Button
                        variant="ghost"
                        size="icon"
                        className="h-8 w-8 text-muted-foreground"
                        onClick={() => copyToClipboard(value)}
                    >
                        <Copy className="h-3.5 w-3.5" />
                    </Button>
                </TooltipTrigger>
                <TooltipContent>Copy</TooltipContent>
            </Tooltip>
        </div>
    );
}

function SftpTab({ server }: { server: Props['server'] }) {
    const page = usePage();
    const userEmail = (page.props as { auth: { user: { email: string } } }).auth
        .user.email;
    const sftpUsername = `${userEmail}.${server.id}`;
    const sftpAddress = `${server.sftp.host}:${server.sftp.port}`;
    const sftpUrl = `sftp://${sftpUsername}@${server.sftp.host}:${server.sftp.port}`;

    return (
        <div className="space-y-4">
            <SettingsPanel>
                <Heading
                    variant="small"
                    title="SFTP connection"
                    description="Connect to this server's files using an SFTP client. Use the same password you use to log into the Panel to authorize SFTP access."
                />

                <div className="mt-6 max-w-xl space-y-3">
                    <SftpDetailRow label="Server address" value={sftpAddress} />
                    <SftpDetailRow label="Username" value={sftpUsername} />
                </div>
            </SettingsPanel>

            <div className="flex items-center gap-3">
                <Button onClick={() => window.open(sftpUrl, '_self')}>
                    Open in SFTP client
                </Button>
                <Button
                    variant="secondary"
                    onClick={() => copyToClipboard(sftpUrl)}
                >
                    <Copy className="h-4 w-4" />
                    Copy connection URL
                </Button>
            </div>
        </div>
    );
}
