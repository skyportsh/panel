import { Link, router, useForm } from '@inertiajs/react';
import { useState } from 'react';
import {
    ActionRow,
    DetailList,
    RecordPage,
    RecordSection,
} from '@/components/admin/record-page';
import { ConfirmDeleteDialog } from '@/components/admin/data-table';
import CargoBayIcon from '@/components/cargo-bay-icon';
import InputError from '@/components/input-error';
import { Button } from '@/components/ui/button';
import { Input } from '@/components/ui/input';
import { Label } from '@/components/ui/label';
import { SearchableSelect } from '@/components/ui/searchable-select';
import { toast } from '@/components/ui/sonner';
import { Spinner } from '@/components/ui/spinner';
import { formatDate, formatRelativeTime } from '@/lib/format';
import { assignBay, show as showCargo } from '@/routes/admin/cargo';
import {
    destroy,
    index as adminCargoBays,
    show,
    update,
} from '@/routes/admin/cargo-bays';
import type { AdminCargoBay } from '../cargo-bays';

type BayCargo = {
    id: number;
    name: string;
    author: string;
    servers_count: number;
    bay: string | null;
};

type Props = {
    bay: AdminCargoBay;
    cargo: BayCargo[];
    available: BayCargo[];
    tab: string;
};

const TABS = [
    { id: 'overview', label: 'Overview' },
    { id: 'settings', label: 'Settings' },
    { id: 'cargo', label: 'Cargo' },
    { id: 'danger', label: 'Danger' },
];

function showErrors(errors: Record<string, string>) {
    Object.values(errors).forEach((message) => toast.error(message));
}

function moveCargo(cargoId: number, bayId: number | null) {
    router.put(
        assignBay.url(cargoId),
        { cargo_bay_id: bayId },
        { preserveScroll: true, onError: showErrors },
    );
}

function CargoTable({
    cargo,
    action,
}: {
    cargo: BayCargo[];
    action: (item: BayCargo) => React.ReactNode;
}) {
    return (
        <table className="w-full text-sm">
            <thead>
                <tr className="text-left text-xs text-muted-foreground">
                    <th className="pb-2 font-medium">Cargo</th>
                    <th className="pb-2 font-medium">Servers</th>
                    <th className="pb-2" />
                </tr>
            </thead>
            <tbody className="divide-y divide-border/60">
                {cargo.map((item) => (
                    <tr key={item.id}>
                        <td className="py-2.5">
                            <Link
                                href={showCargo.url(item.id)}
                                className="font-medium text-foreground hover:underline"
                            >
                                {item.name}
                            </Link>
                            <p className="text-xs text-muted-foreground">
                                {item.author}
                            </p>
                        </td>
                        <td className="py-2.5 text-muted-foreground">
                            {item.servers_count}
                        </td>
                        <td className="py-2.5 text-right">{action(item)}</td>
                    </tr>
                ))}
            </tbody>
        </table>
    );
}

export default function ShowCargoBay({ bay, cargo, available, tab }: Props) {
    const [deleting, setDeleting] = useState(false);
    const [working, setWorking] = useState(false);
    const [adding, setAdding] = useState('');
    const form = useForm({
        name: bay.name,
        description: bay.description ?? '',
    });
    const empty = cargo.length === 0;

    return (
        <RecordPage
            title={bay.name}
            subtitle={bay.description || undefined}
            back={{ href: adminCargoBays.url(), label: 'Cargo Bays' }}
            breadcrumbs={[
                { title: 'Admin', href: '/admin' },
                { title: 'Cargo Bays', href: adminCargoBays.url() },
                { title: bay.name, href: show.url(bay.id) },
            ]}
            leading={
                <div className="flex size-12 shrink-0 items-center justify-center rounded-lg bg-muted">
                    <CargoBayIcon className="size-6 text-muted-foreground" />
                </div>
            }
            badges={
                bay.depot_category && (
                    <span className="rounded-full bg-brand/12 px-2 py-0.5 text-xs font-medium text-brand dark:text-[#ff8a6b]">
                        Fed by depot
                    </span>
                )
            }
            tabs={TABS}
            tab={tab}
            overlays={
                <ConfirmDeleteDialog
                    open={deleting}
                    onOpenChange={setDeleting}
                    title={`Delete ${bay.name}?`}
                    description="This can't be undone."
                    loading={working}
                    onConfirm={() => {
                        setWorking(true);
                        router.delete(destroy.url(bay.id), {
                            onSuccess: () => setDeleting(false),
                            onError: showErrors,
                            onFinish: () => setWorking(false),
                        });
                    }}
                />
            }
        >
            {(active) => (
                <>
                    {active === 'overview' && (
                        <div className="grid gap-4 lg:grid-cols-3">
                            <RecordSection
                                title="Cargo bay"
                                className="lg:col-span-2"
                            >
                                <DetailList
                                    items={[
                                        {
                                            label: 'Bay ID',
                                            value: `#${bay.id}`,
                                        },
                                        { label: 'Name', value: bay.name },
                                        {
                                            label: 'Depot category',
                                            value:
                                                bay.depot_category ??
                                                'None (made by hand)',
                                        },
                                        {
                                            label: 'Created',
                                            value: formatDate(
                                                bay.created_at,
                                                true,
                                            ),
                                        },
                                        {
                                            label: 'Last updated',
                                            value: formatRelativeTime(
                                                bay.updated_at,
                                            ),
                                        },
                                    ]}
                                />
                            </RecordSection>
                            <div className="space-y-4">
                                <RecordSection title="Cargo">
                                    <p className="text-3xl font-semibold text-foreground">
                                        {cargo.length}
                                    </p>
                                </RecordSection>
                                <RecordSection title="Servers">
                                    <p className="text-3xl font-semibold text-foreground">
                                        {cargo.reduce(
                                            (total, item) =>
                                                total + item.servers_count,
                                            0,
                                        )}
                                    </p>
                                    <p className="mt-1 text-xs text-muted-foreground">
                                        Built from cargo in this bay
                                    </p>
                                </RecordSection>
                            </div>
                        </div>
                    )}

                    {active === 'settings' && (
                        <RecordSection title="Details" className="max-w-xl">
                            <form
                                onSubmit={(event) => {
                                    event.preventDefault();
                                    form.patch(update.url(bay.id), {
                                        preserveScroll: true,
                                        onSuccess: () =>
                                            toast.success('Cargo bay updated'),
                                        onError: showErrors,
                                    });
                                }}
                                className="space-y-4"
                            >
                                <div className="grid gap-2">
                                    <Label htmlFor="bay-name">Name</Label>
                                    <Input
                                        id="bay-name"
                                        value={form.data.name}
                                        onChange={(event) =>
                                            form.setData(
                                                'name',
                                                event.target.value,
                                            )
                                        }
                                        required
                                    />
                                    <InputError message={form.errors.name} />
                                </div>
                                <div className="grid gap-2">
                                    <Label htmlFor="bay-description">
                                        Description
                                    </Label>
                                    <Input
                                        id="bay-description"
                                        value={form.data.description}
                                        onChange={(event) =>
                                            form.setData(
                                                'description',
                                                event.target.value,
                                            )
                                        }
                                    />
                                    <InputError
                                        message={form.errors.description}
                                    />
                                </div>
                                <div className="flex justify-end">
                                    <Button
                                        type="submit"
                                        disabled={
                                            form.processing || !form.isDirty
                                        }
                                    >
                                        {form.processing && <Spinner />}
                                        Save changes
                                    </Button>
                                </div>
                            </form>
                        </RecordSection>
                    )}

                    {active === 'cargo' && (
                        <div className="space-y-4">
                            <RecordSection
                                title="Add cargo"
                                description="Moving cargo here takes it out of the bay it's in now. Its servers aren't affected."
                            >
                                <div className="flex max-w-xl gap-2">
                                    <SearchableSelect
                                        className="flex-1"
                                        options={available.map((item) => ({
                                            value: String(item.id),
                                            label: item.name,
                                            description: item.bay
                                                ? `In ${item.bay}`
                                                : 'Not in a bay',
                                        }))}
                                        value={adding}
                                        onValueChange={setAdding}
                                        placeholder="Choose cargo"
                                        searchPlaceholder="Search cargo"
                                        emptyMessage="All cargo is already here."
                                        disabled={available.length === 0}
                                    />
                                    <Button
                                        disabled={!adding}
                                        onClick={() => {
                                            moveCargo(Number(adding), bay.id);
                                            setAdding('');
                                        }}
                                    >
                                        Add to bay
                                    </Button>
                                </div>
                            </RecordSection>

                            <RecordSection
                                title={`In this bay (${cargo.length})`}
                            >
                                {empty ? (
                                    <p className="text-sm text-muted-foreground">
                                        This bay is empty.
                                    </p>
                                ) : (
                                    <CargoTable
                                        cargo={cargo}
                                        action={(item) => (
                                            <Button
                                                variant="ghost"
                                                size="sm"
                                                onClick={() =>
                                                    moveCargo(item.id, null)
                                                }
                                            >
                                                Remove
                                            </Button>
                                        )}
                                    />
                                )}
                            </RecordSection>
                        </div>
                    )}

                    {active === 'danger' && (
                        <RecordSection title="Danger zone">
                            <ActionRow
                                title="Delete cargo bay"
                                description={
                                    empty
                                        ? 'Permanently remove this bay.'
                                        : `It still holds ${cargo.length} cargo. Move or remove them first.`
                                }
                            >
                                <Button
                                    variant="destructive"
                                    size="sm"
                                    disabled={!empty}
                                    onClick={() => setDeleting(true)}
                                >
                                    Delete
                                </Button>
                            </ActionRow>
                        </RecordSection>
                    )}
                </>
            )}
        </RecordPage>
    );
}
