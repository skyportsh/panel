import { Link, router } from '@inertiajs/react';
import { Download, Package, Plus, Trash2, TriangleAlert } from 'lucide-react';
import { useState } from 'react';
import type { ReactNode } from 'react';
import {
    JsonEditor,
    sourceLabel,
    stringifyCargofile,
} from '@/components/admin/cargo-parts';
import type {
    AdminCargo,
    CargoDefinition,
    CargoVariable,
} from '@/components/admin/cargo-parts';
import { ConfirmDeleteDialog } from '@/components/admin/data-table';
import {
    ActionRow,
    DetailList,
    RecordPage,
    RecordSection,
} from '@/components/admin/record-page';
import { Button } from '@/components/ui/button';
import { Checkbox } from '@/components/ui/checkbox';
import { Input } from '@/components/ui/input';
import { Label } from '@/components/ui/label';
import { SearchableSelect } from '@/components/ui/searchable-select';
import { toast } from '@/components/ui/sonner';
import { Spinner } from '@/components/ui/spinner';
import { Switch } from '@/components/ui/switch';
import { formatDate, formatRelativeTime } from '@/lib/format';
import { cn } from '@/lib/utils';
import {
    assignBay,
    destroy,
    index as adminCargo,
    show,
    update,
} from '@/routes/admin/cargo';
import { show as showServer } from '@/routes/admin/servers';

type CargoServer = {
    id: number;
    name: string;
    status: string;
    docker_image: string | null;
    owner: { id: number; name: string };
    node: string | null;
};

type Props = {
    cargo: AdminCargo;
    servers: CargoServer[];
    bays: { id: number; name: string }[];
    tab: string;
};

const TABS = [
    { id: 'overview', label: 'Overview' },
    { id: 'configuration', label: 'Configuration' },
    { id: 'variables', label: 'Variables' },
    { id: 'install', label: 'Install script' },
    { id: 'cargofile', label: '.cargofile' },
    { id: 'servers', label: 'Servers' },
    { id: 'danger', label: 'Danger' },
];

const ENV_NAME = /^[A-Z_][A-Z0-9_]*$/;

const monoArea =
    'w-full rounded-md border border-input bg-background px-3 py-2 font-mono text-xs text-foreground shadow-xs outline-none transition-[color,box-shadow] focus-visible:border-ring focus-visible:ring-[3px] focus-visible:ring-ring/50';

function showErrors(errors: Record<string, string>) {
    Object.values(errors).forEach((message) => toast.error(message));
}

/** Sends `definition` as the cargo's new cargofile; the panel validates and compiles it. */
function useSave(cargo: AdminCargo) {
    const [saving, setSaving] = useState(false);

    const save = (
        definition: CargoDefinition | string,
        extra: { requires_privileged?: boolean } = {},
    ) => {
        setSaving(true);
        router.patch(
            update.url(cargo.id),
            {
                cargofile:
                    typeof definition === 'string'
                        ? definition
                        : stringifyCargofile(definition),
                ...extra,
            },
            {
                preserveScroll: true,
                onSuccess: () => toast.success('Cargo updated'),
                onError: showErrors,
                onFinish: () => setSaving(false),
            },
        );
    };

    return { save, saving };
}

function Field({
    label,
    htmlFor,
    hint,
    children,
    className,
}: {
    label: string;
    htmlFor?: string;
    hint?: ReactNode;
    children: ReactNode;
    className?: string;
}) {
    return (
        <div className={cn('grid gap-2', className)}>
            <Label htmlFor={htmlFor}>{label}</Label>
            {children}
            {hint && <p className="text-xs text-muted-foreground">{hint}</p>}
        </div>
    );
}

function SaveBar({
    dirty,
    saving,
    onReset,
    error,
}: {
    dirty: boolean;
    saving: boolean;
    onReset: () => void;
    error?: string | null;
}) {
    return (
        <div className="flex items-center justify-end gap-3">
            {error ? (
                <p className="mr-auto text-xs text-destructive">{error}</p>
            ) : (
                dirty && (
                    <p className="mr-auto text-xs text-muted-foreground">
                        Unsaved changes
                    </p>
                )
            )}
            <Button
                type="button"
                variant="ghost"
                disabled={!dirty || saving}
                onClick={onReset}
            >
                Discard
            </Button>
            <Button type="submit" disabled={!dirty || saving || !!error}>
                {saving && <Spinner />}
                Save changes
            </Button>
        </div>
    );
}

function lines(value: string): string[] {
    return value
        .split('\n')
        .map((line) => line.trim())
        .filter(Boolean);
}

function ConfigurationTab({ cargo }: { cargo: AdminCargo }) {
    const original = cargo.definition;
    const [draft, setDraft] = useState<CargoDefinition>(original);
    const [images, setImages] = useState<[string, string][]>(
        Object.entries(original.docker_images ?? {}),
    );
    const [features, setFeatures] = useState(original.features.join('\n'));
    const [denylist, setDenylist] = useState(original.file_denylist.join('\n'));
    const { save, saving } = useSave(cargo);

    const next: CargoDefinition = {
        ...draft,
        features: lines(features),
        file_denylist: lines(denylist),
        docker_images: Object.fromEntries(
            images.filter(([label, image]) => label.trim() && image.trim()),
        ),
    };
    const dirty = JSON.stringify(next) !== JSON.stringify(original);
    const labels = images.map(([label]) => label.trim()).filter(Boolean);
    const error = !draft.name.trim()
        ? 'A name is required.'
        : !draft.startup.trim()
          ? 'A startup command is required.'
          : new Set(labels).size !== labels.length
            ? 'Each image needs its own label.'
            : null;

    const set = <K extends keyof CargoDefinition>(
        key: K,
        value: CargoDefinition[K],
    ) => setDraft((current) => ({ ...current, [key]: value }));
    const setConfig = (key: keyof CargoDefinition['config'], value: string) =>
        setDraft((current) => ({
            ...current,
            config: { ...current.config, [key]: value },
        }));

    return (
        <form
            onSubmit={(event) => {
                event.preventDefault();
                save(next);
            }}
            className="space-y-4"
        >
            <div className="grid gap-4 lg:grid-cols-2">
                <RecordSection title="Details">
                    <div className="grid gap-4">
                        <Field label="Name" htmlFor="cargo-name">
                            <Input
                                id="cargo-name"
                                value={draft.name}
                                onChange={(event) =>
                                    set('name', event.target.value)
                                }
                            />
                        </Field>
                        <Field label="Author" htmlFor="cargo-author">
                            <Input
                                id="cargo-author"
                                value={draft.author}
                                onChange={(event) =>
                                    set('author', event.target.value)
                                }
                            />
                        </Field>
                        <Field label="Description" htmlFor="cargo-description">
                            <textarea
                                id="cargo-description"
                                value={draft.description}
                                rows={3}
                                onChange={(event) =>
                                    set('description', event.target.value)
                                }
                                className={cn(monoArea, 'font-sans text-sm')}
                            />
                        </Field>
                    </div>
                </RecordSection>

                <RecordSection title="Process">
                    <div className="grid gap-4">
                        <Field
                            label="Startup command"
                            htmlFor="cargo-startup"
                            hint={
                                <>
                                    Reference variables as{' '}
                                    <code className="font-mono">
                                        {'{{SERVER_MEMORY}}'}
                                    </code>{' '}
                                    or any variable's environment name.
                                </>
                            }
                        >
                            <textarea
                                id="cargo-startup"
                                value={draft.startup}
                                rows={3}
                                onChange={(event) =>
                                    set('startup', event.target.value)
                                }
                                className={monoArea}
                            />
                        </Field>
                        <Field
                            label="Stop command"
                            htmlFor="cargo-stop"
                            hint="Sent to the console to stop the server. ^C sends SIGINT instead."
                        >
                            <Input
                                id="cargo-stop"
                                value={draft.config.stop}
                                onChange={(event) =>
                                    setConfig('stop', event.target.value)
                                }
                                className="font-mono"
                            />
                        </Field>
                        <Field
                            label="Startup detection"
                            htmlFor="cargo-config-startup"
                            hint='JSON the daemon reads to tell when the server is up, such as {"done": "Done ("}.'
                        >
                            <Input
                                id="cargo-config-startup"
                                value={draft.config.startup}
                                onChange={(event) =>
                                    setConfig('startup', event.target.value)
                                }
                                className="font-mono"
                            />
                        </Field>
                    </div>
                </RecordSection>
            </div>

            <RecordSection
                title="Docker images"
                description="The runtime images users can pick between. The first is the default for new servers."
                actions={
                    <Button
                        type="button"
                        size="sm"
                        variant="ghost"
                        className="h-7"
                        onClick={() => setImages([...images, ['', '']])}
                    >
                        <Plus className="size-3.5" />
                        Add image
                    </Button>
                }
            >
                <div className="space-y-2">
                    {images.length === 0 && (
                        <p className="text-sm text-muted-foreground">
                            No images. Servers will fail to start without one.
                        </p>
                    )}
                    {images.map(([label, image], index) => (
                        <div key={index} className="flex items-center gap-2">
                            <Input
                                aria-label="Image label"
                                placeholder="Java 21"
                                value={label}
                                onChange={(event) =>
                                    setImages(
                                        images.map((row, at) =>
                                            at === index
                                                ? [event.target.value, row[1]]
                                                : row,
                                        ),
                                    )
                                }
                                className="w-48 shrink-0"
                            />
                            <Input
                                aria-label="Image"
                                placeholder="ghcr.io/skyportsh/yolks:java_21"
                                value={image}
                                onChange={(event) =>
                                    setImages(
                                        images.map((row, at) =>
                                            at === index
                                                ? [row[0], event.target.value]
                                                : row,
                                        ),
                                    )
                                }
                                className="min-w-0 flex-1 font-mono"
                            />
                            <Button
                                type="button"
                                size="icon"
                                variant="ghost"
                                aria-label="Remove image"
                                onClick={() =>
                                    setImages(
                                        images.filter((_, at) => at !== index),
                                    )
                                }
                            >
                                <Trash2 className="size-4" />
                            </Button>
                        </div>
                    ))}
                </div>
            </RecordSection>

            <div className="grid gap-4 lg:grid-cols-2">
                <RecordSection title="Files">
                    <div className="grid gap-4">
                        <Field
                            label="Configuration files"
                            htmlFor="cargo-config-files"
                            hint="JSON describing the config files the daemon rewrites before each start."
                        >
                            <textarea
                                id="cargo-config-files"
                                value={draft.config.files}
                                rows={6}
                                onChange={(event) =>
                                    setConfig('files', event.target.value)
                                }
                                className={monoArea}
                            />
                        </Field>
                        <Field
                            label="File denylist"
                            htmlFor="cargo-denylist"
                            hint="One path per line. Users can't change these files."
                        >
                            <textarea
                                id="cargo-denylist"
                                value={denylist}
                                rows={3}
                                onChange={(event) =>
                                    setDenylist(event.target.value)
                                }
                                className={monoArea}
                            />
                        </Field>
                    </div>
                </RecordSection>

                <RecordSection title="Features">
                    <Field
                        label="Feature flags"
                        htmlFor="cargo-features"
                        hint="One per line, such as eula or java_version. They turn on panel helpers for this game."
                    >
                        <textarea
                            id="cargo-features"
                            value={features}
                            rows={4}
                            onChange={(event) =>
                                setFeatures(event.target.value)
                            }
                            className={monoArea}
                        />
                    </Field>
                </RecordSection>
            </div>

            <SaveBar
                dirty={dirty}
                saving={saving}
                error={dirty ? error : null}
                onReset={() => {
                    setDraft(original);
                    setImages(Object.entries(original.docker_images ?? {}));
                    setFeatures(original.features.join('\n'));
                    setDenylist(original.file_denylist.join('\n'));
                }}
            />
        </form>
    );
}

const BLANK_VARIABLE: CargoVariable = {
    name: '',
    description: '',
    env_variable: '',
    default_value: '',
    user_viewable: true,
    user_editable: true,
    rules: 'nullable|string',
    field_type: 'text',
};

function variableError(
    variable: CargoVariable,
    all: CargoVariable[],
): string | null {
    if (!variable.name.trim()) {
        return 'Give the variable a name.';
    }
    if (!ENV_NAME.test(variable.env_variable)) {
        return 'Use upper case letters, digits and underscores, such as SERVER_JARFILE.';
    }
    if (
        all.filter((other) => other.env_variable === variable.env_variable)
            .length > 1
    ) {
        return 'Another variable already uses this name.';
    }

    return null;
}

function VariablesTab({ cargo }: { cargo: AdminCargo }) {
    const original = cargo.definition.variables;
    const [variables, setVariables] = useState<CargoVariable[]>(original);
    const [open, setOpen] = useState<number | null>(null);
    const { save, saving } = useSave(cargo);
    const dirty = JSON.stringify(variables) !== JSON.stringify(original);
    const errors = variables.map((variable) =>
        variableError(variable, variables),
    );
    const firstError = errors.findIndex(Boolean);

    const change = (index: number, patch: Partial<CargoVariable>) =>
        setVariables(
            variables.map((variable, at) =>
                at === index ? { ...variable, ...patch } : variable,
            ),
        );

    return (
        <form
            onSubmit={(event) => {
                event.preventDefault();
                save({ ...cargo.definition, variables });
            }}
            className="space-y-4"
        >
            <RecordSection
                title={`Variables (${variables.length})`}
                description="Environment variables passed to the server and its install script. Users see and change them from their server's startup page when allowed."
                actions={
                    <Button
                        type="button"
                        size="sm"
                        variant="ghost"
                        className="h-7"
                        onClick={() => {
                            setVariables([...variables, BLANK_VARIABLE]);
                            setOpen(variables.length);
                        }}
                    >
                        <Plus className="size-3.5" />
                        Add variable
                    </Button>
                }
            >
                {variables.length === 0 ? (
                    <p className="text-sm text-muted-foreground">
                        No variables yet.
                    </p>
                ) : (
                    <div className="divide-y divide-border/60">
                        {variables.map((variable, index) => (
                            <div
                                key={index}
                                className="py-3 first:pt-0 last:pb-0"
                            >
                                <button
                                    type="button"
                                    className="flex w-full items-center gap-4 text-left"
                                    onClick={() =>
                                        setOpen(open === index ? null : index)
                                    }
                                >
                                    <div className="min-w-0 flex-1">
                                        <p className="truncate text-sm font-medium text-foreground">
                                            {variable.name || 'New variable'}
                                        </p>
                                        <p className="truncate font-mono text-xs text-muted-foreground">
                                            {variable.env_variable || '—'}
                                            {variable.default_value &&
                                                ` = ${variable.default_value}`}
                                        </p>
                                    </div>
                                    {errors[index] && (
                                        <TriangleAlert className="size-4 shrink-0 text-destructive" />
                                    )}
                                    <span
                                        className={cn(
                                            'shrink-0 rounded-full px-2 py-0.5 text-xs',
                                            variable.user_viewable
                                                ? 'bg-muted text-muted-foreground'
                                                : 'bg-amber-500/10 text-amber-700 dark:text-amber-400',
                                        )}
                                    >
                                        {variable.user_viewable
                                            ? variable.user_editable
                                                ? 'User editable'
                                                : 'Read only'
                                            : 'Hidden'}
                                    </span>
                                </button>

                                {open === index && (
                                    <div className="mt-4 grid gap-4 sm:grid-cols-2">
                                        <Field label="Name">
                                            <Input
                                                value={variable.name}
                                                onChange={(event) =>
                                                    change(index, {
                                                        name: event.target
                                                            .value,
                                                    })
                                                }
                                            />
                                        </Field>
                                        <Field label="Environment variable">
                                            <Input
                                                value={variable.env_variable}
                                                onChange={(event) =>
                                                    change(index, {
                                                        env_variable:
                                                            event.target.value.toUpperCase(),
                                                    })
                                                }
                                                className="font-mono"
                                            />
                                        </Field>
                                        <Field
                                            label="Description"
                                            className="sm:col-span-2"
                                        >
                                            <Input
                                                value={variable.description}
                                                onChange={(event) =>
                                                    change(index, {
                                                        description:
                                                            event.target.value,
                                                    })
                                                }
                                            />
                                        </Field>
                                        <Field label="Default value">
                                            <Input
                                                value={variable.default_value}
                                                onChange={(event) =>
                                                    change(index, {
                                                        default_value:
                                                            event.target.value,
                                                    })
                                                }
                                                className="font-mono"
                                            />
                                        </Field>
                                        <Field
                                            label="Rules"
                                            hint="Laravel-style rules, such as required|integer|between:1,100."
                                        >
                                            <Input
                                                value={variable.rules}
                                                onChange={(event) =>
                                                    change(index, {
                                                        rules: event.target
                                                            .value,
                                                    })
                                                }
                                                className="font-mono"
                                            />
                                        </Field>
                                        <div className="flex flex-wrap items-center gap-6 sm:col-span-2">
                                            <label className="flex items-center gap-2 text-sm">
                                                <Switch
                                                    checked={
                                                        variable.user_viewable
                                                    }
                                                    onCheckedChange={(
                                                        checked,
                                                    ) =>
                                                        change(index, {
                                                            user_viewable:
                                                                checked,
                                                            user_editable:
                                                                checked &&
                                                                variable.user_editable,
                                                        })
                                                    }
                                                />
                                                Users can see it
                                            </label>
                                            <label className="flex items-center gap-2 text-sm">
                                                <Switch
                                                    checked={
                                                        variable.user_editable
                                                    }
                                                    disabled={
                                                        !variable.user_viewable
                                                    }
                                                    onCheckedChange={(
                                                        checked,
                                                    ) =>
                                                        change(index, {
                                                            user_editable:
                                                                checked,
                                                        })
                                                    }
                                                />
                                                Users can change it
                                            </label>
                                            <Button
                                                type="button"
                                                variant="ghost"
                                                size="sm"
                                                className="ml-auto text-destructive hover:text-destructive"
                                                onClick={() => {
                                                    setVariables(
                                                        variables.filter(
                                                            (_, at) =>
                                                                at !== index,
                                                        ),
                                                    );
                                                    setOpen(null);
                                                }}
                                            >
                                                <Trash2 className="size-3.5" />
                                                Remove
                                            </Button>
                                        </div>
                                        {errors[index] && (
                                            <p className="text-xs text-destructive sm:col-span-2">
                                                {errors[index]}
                                            </p>
                                        )}
                                    </div>
                                )}
                            </div>
                        ))}
                    </div>
                )}
            </RecordSection>

            <SaveBar
                dirty={dirty}
                saving={saving}
                error={
                    firstError === -1
                        ? null
                        : `${variables[firstError].name || 'A new variable'}: ${errors[firstError]}`
                }
                onReset={() => {
                    setVariables(original);
                    setOpen(null);
                }}
            />
        </form>
    );
}

function InstallTab({ cargo }: { cargo: AdminCargo }) {
    const original = cargo.definition.scripts.installation;
    const [install, setInstall] = useState(original);
    const [privileged, setPrivileged] = useState(cargo.requires_privileged);
    const { save, saving } = useSave(cargo);
    const dirty =
        JSON.stringify(install) !== JSON.stringify(original) ||
        privileged !== cargo.requires_privileged;

    return (
        <form
            onSubmit={(event) => {
                event.preventDefault();
                save(
                    {
                        ...cargo.definition,
                        scripts: { installation: install },
                    },
                    { requires_privileged: privileged },
                );
            }}
            className="space-y-4"
        >
            <div className="grid gap-4 lg:grid-cols-[320px_minmax(0,1fr)]">
                <RecordSection title="Container">
                    <div className="grid gap-4">
                        <Field
                            label="Install image"
                            htmlFor="install-container"
                        >
                            <Input
                                id="install-container"
                                value={install.container}
                                placeholder="ghcr.io/skyportsh/installers:debian"
                                onChange={(event) =>
                                    setInstall({
                                        ...install,
                                        container: event.target.value,
                                    })
                                }
                                className="font-mono"
                            />
                        </Field>
                        <Field
                            label="Entrypoint"
                            htmlFor="install-entrypoint"
                            hint="The shell that runs the script, such as bash or ash."
                        >
                            <Input
                                id="install-entrypoint"
                                value={install.entrypoint}
                                onChange={(event) =>
                                    setInstall({
                                        ...install,
                                        entrypoint: event.target.value,
                                    })
                                }
                                className="font-mono"
                            />
                        </Field>
                    </div>
                </RecordSection>

                <RecordSection
                    title="Script"
                    description="Runs once when a server is created or reinstalled, with the server's files mounted at /mnt/server."
                >
                    <textarea
                        aria-label="Install script"
                        value={install.script}
                        rows={18}
                        spellCheck={false}
                        onChange={(event) =>
                            setInstall({
                                ...install,
                                script: event.target.value,
                            })
                        }
                        className={monoArea}
                    />
                </RecordSection>
            </div>

            <div
                className={cn(
                    'rounded-lg border p-4',
                    privileged
                        ? 'border-destructive/60 bg-destructive/5'
                        : 'border-border/70',
                )}
            >
                <div className="flex items-start gap-3">
                    <Checkbox
                        id="cargo-requires-privileged"
                        checked={privileged}
                        onCheckedChange={(checked) =>
                            setPrivileged(checked === true)
                        }
                    />
                    <div className="grid gap-1">
                        <Label
                            htmlFor="cargo-requires-privileged"
                            className="flex items-center gap-1.5 text-destructive"
                        >
                            <TriangleAlert className="size-3.5" />
                            Run the install script in a privileged container
                        </Label>
                        <p className="text-xs text-muted-foreground">
                            Dangerous. A privileged container has full access to
                            the node's devices and kernel, so the install script
                            and image can take over the host. Only enable this
                            for cargo you wrote or fully trust. Imported cargo
                            and eggs never enable it automatically.
                        </p>
                    </div>
                </div>
            </div>

            <SaveBar
                dirty={dirty}
                saving={saving}
                onReset={() => {
                    setInstall(original);
                    setPrivileged(cargo.requires_privileged);
                }}
            />
        </form>
    );
}

function CargofileTab({
    cargo,
    onExport,
}: {
    cargo: AdminCargo;
    onExport: () => void;
}) {
    const original = cargo.cargofile || stringifyCargofile(cargo.definition);
    const [text, setText] = useState(original);
    const { save, saving } = useSave(cargo);
    let error: string | null = null;
    try {
        JSON.parse(text);
    } catch {
        error = 'This is not valid JSON.';
    }

    return (
        <form
            onSubmit={(event) => {
                event.preventDefault();
                save(text);
            }}
            className="space-y-4"
        >
            <RecordSection
                title=".cargofile"
                description="The whole definition as JSON, for changes the other tabs don't cover. A pasted Pterodactyl egg is converted when you save."
                actions={
                    <Button
                        type="button"
                        size="sm"
                        variant="ghost"
                        className="h-7"
                        onClick={onExport}
                    >
                        <Download className="size-3.5" />
                        Export
                    </Button>
                }
            >
                <JsonEditor
                    id="cargo-cargofile"
                    value={text}
                    onChange={setText}
                />
            </RecordSection>
            <SaveBar
                dirty={text !== original}
                saving={saving}
                error={text !== original ? error : null}
                onReset={() => setText(original)}
            />
        </form>
    );
}

export default function ShowCargo({ cargo, servers, bays, tab }: Props) {
    const [deleting, setDeleting] = useState(false);
    const [working, setWorking] = useState(false);
    const definition = cargo.definition;
    const inUse = servers.length > 0;

    const exportCargofile = () => {
        const blob = new Blob(
            [cargo.cargofile || stringifyCargofile(definition)],
            { type: 'application/json;charset=utf-8' },
        );
        const url = URL.createObjectURL(blob);
        const link = document.createElement('a');
        link.href = url;
        link.download = `${cargo.slug || cargo.name}.cargofile`;
        link.click();
        URL.revokeObjectURL(url);
    };

    return (
        <RecordPage
            title={cargo.name}
            subtitle={`by ${cargo.author}`}
            back={{ href: adminCargo.url(), label: 'Cargo' }}
            breadcrumbs={[
                { title: 'Admin', href: '/admin' },
                { title: 'Cargo', href: adminCargo.url() },
                { title: cargo.name, href: show.url(cargo.id) },
            ]}
            leading={
                <div className="flex size-12 shrink-0 items-center justify-center rounded-lg bg-muted">
                    <Package className="size-6 text-muted-foreground" />
                </div>
            }
            badges={
                <>
                    <span className="rounded-full bg-muted px-2 py-0.5 text-xs font-medium text-muted-foreground">
                        {sourceLabel(cargo.source_type)}
                    </span>
                    {cargo.requires_privileged && (
                        <span className="inline-flex items-center gap-1 rounded-full bg-destructive/10 px-2 py-0.5 text-xs font-medium text-destructive">
                            <TriangleAlert className="size-3" />
                            Privileged install
                        </span>
                    )}
                </>
            }
            actions={
                <Button variant="outline" size="sm" onClick={exportCargofile}>
                    <Download className="size-3.5" />
                    Export
                </Button>
            }
            tabs={TABS}
            tab={tab}
            overlays={
                <ConfirmDeleteDialog
                    open={deleting}
                    onOpenChange={setDeleting}
                    title={`Delete ${cargo.name}?`}
                    description="This can't be undone. The cargo is permanently removed from the panel."
                    loading={working}
                    onConfirm={() => {
                        setWorking(true);
                        router.delete(destroy.url(cargo.id), {
                            onSuccess: () => setDeleting(false),
                            onError: showErrors,
                            onFinish: () => setWorking(false),
                        });
                    }}
                />
            }
        >
            {(active) => (
                <div key={cargo.updated_at}>
                    {active === 'overview' && (
                        <div className="grid gap-4 lg:grid-cols-3">
                            <div className="space-y-4 lg:col-span-2">
                                <RecordSection title="Cargo">
                                    <DetailList
                                        items={[
                                            {
                                                label: 'Cargo ID',
                                                value: `#${cargo.id}`,
                                            },
                                            {
                                                label: 'Slug',
                                                value: cargo.slug,
                                            },
                                            {
                                                label: 'Author',
                                                value: cargo.author,
                                            },
                                            {
                                                label: 'Format',
                                                value: definition.meta.version,
                                            },
                                            {
                                                label: 'Created',
                                                value: formatDate(
                                                    cargo.created_at,
                                                    true,
                                                ),
                                            },
                                            {
                                                label: 'Last updated',
                                                value: formatRelativeTime(
                                                    cargo.updated_at,
                                                ),
                                            },
                                        ]}
                                    />
                                </RecordSection>
                                <RecordSection title="Startup command">
                                    <pre className="overflow-x-auto font-mono text-xs whitespace-pre-wrap text-foreground">
                                        {definition.startup}
                                    </pre>
                                </RecordSection>
                                <RecordSection title="Description">
                                    <p className="text-sm text-muted-foreground">
                                        {cargo.description ||
                                            'No description provided.'}
                                    </p>
                                </RecordSection>
                            </div>
                            <div className="space-y-4">
                                <RecordSection title="Cargo bay">
                                    <SearchableSelect
                                        options={[
                                            {
                                                value: 'none',
                                                label: 'Not in a bay',
                                            },
                                            ...bays.map((bay) => ({
                                                value: String(bay.id),
                                                label: bay.name,
                                            })),
                                        ]}
                                        value={
                                            cargo.cargo_bay_id === null
                                                ? 'none'
                                                : String(cargo.cargo_bay_id)
                                        }
                                        onValueChange={(value) =>
                                            router.put(
                                                assignBay.url(cargo.id),
                                                {
                                                    cargo_bay_id:
                                                        value === 'none'
                                                            ? null
                                                            : Number(value),
                                                },
                                                {
                                                    preserveScroll: true,
                                                    onError: showErrors,
                                                },
                                            )
                                        }
                                        searchPlaceholder="Search bays"
                                    />
                                </RecordSection>
                                <RecordSection title="Servers">
                                    <p className="text-3xl font-semibold text-foreground">
                                        {servers.length}
                                    </p>
                                </RecordSection>
                                <RecordSection title="Variables">
                                    <p className="text-3xl font-semibold text-foreground">
                                        {cargo.variables_count}
                                    </p>
                                </RecordSection>
                                <RecordSection title="Docker images">
                                    <ul className="space-y-1.5">
                                        {Object.entries(
                                            definition.docker_images ?? {},
                                        ).map(([label, image]) => (
                                            <li key={label} className="min-w-0">
                                                <p className="text-sm font-medium text-foreground">
                                                    {label}
                                                </p>
                                                <p className="truncate font-mono text-xs text-muted-foreground">
                                                    {image}
                                                </p>
                                            </li>
                                        ))}
                                    </ul>
                                </RecordSection>
                            </div>
                        </div>
                    )}

                    {active === 'configuration' && (
                        <ConfigurationTab cargo={cargo} />
                    )}
                    {active === 'variables' && <VariablesTab cargo={cargo} />}
                    {active === 'install' && <InstallTab cargo={cargo} />}
                    {active === 'cargofile' && (
                        <CargofileTab
                            cargo={cargo}
                            onExport={exportCargofile}
                        />
                    )}

                    {active === 'servers' && (
                        <RecordSection title={`Servers (${servers.length})`}>
                            {servers.length === 0 ? (
                                <p className="text-sm text-muted-foreground">
                                    No servers use this cargo.
                                </p>
                            ) : (
                                <table className="w-full text-sm">
                                    <thead>
                                        <tr className="text-left text-xs text-muted-foreground">
                                            <th className="pb-2 font-medium">
                                                Server
                                            </th>
                                            <th className="pb-2 font-medium">
                                                Owner
                                            </th>
                                            <th className="pb-2 font-medium">
                                                Node
                                            </th>
                                            <th className="pb-2 font-medium">
                                                Image
                                            </th>
                                        </tr>
                                    </thead>
                                    <tbody className="divide-y divide-border/60">
                                        {servers.map((server) => (
                                            <tr key={server.id}>
                                                <td className="py-2.5">
                                                    <Link
                                                        href={showServer.url(
                                                            server.id,
                                                        )}
                                                        className="font-medium text-foreground hover:underline"
                                                    >
                                                        {server.name}
                                                    </Link>
                                                </td>
                                                <td className="py-2.5 text-muted-foreground">
                                                    {server.owner.name}
                                                </td>
                                                <td className="py-2.5 text-muted-foreground">
                                                    {server.node ?? '—'}
                                                </td>
                                                <td className="max-w-64 truncate py-2.5 font-mono text-xs text-muted-foreground">
                                                    {server.docker_image ??
                                                        'Default'}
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
                            <ActionRow
                                title="Delete cargo"
                                description={
                                    inUse
                                        ? `${servers.length} server${servers.length === 1 ? ' uses' : 's use'} this cargo. Move or delete them first.`
                                        : 'Permanently remove this cargo from the panel.'
                                }
                            >
                                <Button
                                    variant="destructive"
                                    size="sm"
                                    disabled={inUse}
                                    onClick={() => setDeleting(true)}
                                >
                                    Delete
                                </Button>
                            </ActionRow>
                        </RecordSection>
                    )}
                </div>
            )}
        </RecordPage>
    );
}
