import { Search } from 'lucide-react';
import { useMemo, useState } from 'react';
import { Button } from '@/components/ui/button';
import { Checkbox } from '@/components/ui/checkbox';
import { Input } from '@/components/ui/input';
import { Label } from '@/components/ui/label';

export type ApiPermissionDefinition = {
    key: string;
    label: string;
    description: string;
};

export type ApiPermissionGroup = {
    id: string;
    label: string;
    description: string;
    permissions: ApiPermissionDefinition[];
};

export type ApiKeyItem = {
    id: number;
    type: 'client' | 'application';
    identifier: string;
    masked_token: string;
    name: string;
    permissions: string[];
    allowed_ips: string[] | null;
    allowed_servers: number[] | null;
    rate_limit: number | null;
    is_active: boolean;
    is_expired: boolean;
    is_revoked: boolean;
    expires_at: string | null;
    last_used_at: string | null;
    last_used_ip: string | null;
    revoked_at: string | null;
    created_at: string | null;
    updated_at: string | null;
    user?: {
        id: number;
        name: string;
        email: string;
        is_admin: boolean;
    };
};

export function PermissionMatrix({
    idPrefix,
    groups,
    available,
    selected,
    onChange,
}: {
    idPrefix: string;
    groups: ApiPermissionGroup[];
    available: string[];
    selected: string[];
    onChange: (permissions: string[]) => void;
}) {
    const [search, setSearch] = useState('');

    const hasWildcard = selected.includes('*');
    const normalizedSelected = useMemo(
        () => (hasWildcard ? available : selected),
        [hasWildcard, available, selected],
    );

    const allSelected =
        available.length > 0 &&
        (hasWildcard ||
            available.every((permission) =>
                normalizedSelected.includes(permission),
            ));

    const someSelected =
        !allSelected &&
        available.some((permission) => normalizedSelected.includes(permission));

    const readOnlyKeys = useMemo(
        () =>
            available.filter(
                (permission) =>
                    permission.endsWith('.read') ||
                    permission === 'backup.download' ||
                    permission === 'control.console',
            ),
        [available],
    );

    const filteredGroups = useMemo(() => {
        const term = search.trim().toLowerCase();
        if (!term) {
            return groups;
        }

        return groups
            .map((group) => ({
                ...group,
                permissions: group.permissions.filter(
                    (permission) =>
                        permission.key.toLowerCase().includes(term) ||
                        permission.label.toLowerCase().includes(term) ||
                        permission.description.toLowerCase().includes(term) ||
                        group.label.toLowerCase().includes(term),
                ),
            }))
            .filter((group) => group.permissions.length > 0);
    }, [groups, search]);

    const toggleAll = () => {
        onChange(allSelected ? [] : [...available]);
    };

    const selectReadOnly = () => {
        onChange([...readOnlyKeys]);
    };

    const toggleGroup = (group: ApiPermissionGroup) => {
        const groupKeys = group.permissions.map((permission) => permission.key);
        const groupAllSelected = groupKeys.every((key) =>
            normalizedSelected.includes(key),
        );

        if (groupAllSelected) {
            onChange(
                normalizedSelected.filter((key) => !groupKeys.includes(key)),
            );

            return;
        }

        onChange(Array.from(new Set([...normalizedSelected, ...groupKeys])));
    };

    const togglePermission = (permission: string) => {
        if (normalizedSelected.includes(permission)) {
            onChange(normalizedSelected.filter((item) => item !== permission));

            return;
        }

        onChange([...normalizedSelected, permission]);
    };

    return (
        <div className="space-y-4">
            <div className="flex flex-wrap items-center justify-between gap-2 border-b border-border/60 pb-3">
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
                        className="cursor-pointer text-xs font-medium"
                    >
                        Select all permissions ({normalizedSelected.length}/
                        {available.length})
                    </Label>
                </div>

                <div className="flex flex-wrap items-center gap-2">
                    <Button
                        type="button"
                        variant="outline"
                        size="sm"
                        className="h-7 text-xs"
                        onClick={selectReadOnly}
                    >
                        Read-only preset
                    </Button>
                    <Button
                        type="button"
                        variant="ghost"
                        size="sm"
                        className="h-7 text-xs"
                        onClick={() => onChange([])}
                    >
                        Clear
                    </Button>
                </div>
            </div>

            <div className="relative">
                <Search className="pointer-events-none absolute top-2.5 left-2.5 h-3.5 w-3.5 text-muted-foreground" />
                <Input
                    value={search}
                    onChange={(event) => setSearch(event.target.value)}
                    placeholder="Filter permissions (e.g. backup.create, admin.servers, file.read)..."
                    className="h-8 pl-8 text-xs"
                />
            </div>

            <div className="relative max-h-80 space-y-3 overflow-y-auto pr-1">
                {filteredGroups.map((group) => {
                    const groupKeys = group.permissions.map((p) => p.key);
                    const groupAllSelected = groupKeys.every((key) =>
                        normalizedSelected.includes(key),
                    );
                    const groupSomeSelected =
                        !groupAllSelected &&
                        groupKeys.some((key) =>
                            normalizedSelected.includes(key),
                        );

                    return (
                        <div
                            key={group.id}
                            className="rounded-lg border border-border/70 bg-muted/20 p-3"
                        >
                            <div className="flex items-start justify-between gap-2">
                                <div className="flex items-start gap-2.5">
                                    <Checkbox
                                        id={`${idPrefix}-group-${group.id}`}
                                        className="mt-0.5"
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
                                    />
                                    <div>
                                        <Label
                                            htmlFor={`${idPrefix}-group-${group.id}`}
                                            className="cursor-pointer text-xs font-semibold text-foreground"
                                        >
                                            {group.label}
                                        </Label>
                                        <p className="text-[11px] text-muted-foreground">
                                            {group.description}
                                        </p>
                                    </div>
                                </div>
                                <span className="font-mono text-[11px] text-muted-foreground">
                                    {
                                        groupKeys.filter((k) =>
                                            normalizedSelected.includes(k),
                                        ).length
                                    }
                                    /{groupKeys.length}
                                </span>
                            </div>

                            <div className="mt-3 grid gap-2 sm:grid-cols-2">
                                {group.permissions.map((permission) => {
                                    const checked = normalizedSelected.includes(
                                        permission.key,
                                    );
                                    const fieldId = `${idPrefix}-${permission.key}`;

                                    return (
                                        <label
                                            key={permission.key}
                                            htmlFor={fieldId}
                                            className="flex cursor-pointer items-start gap-2 rounded-md border border-border/50 bg-background/80 p-2 transition-colors hover:border-border"
                                        >
                                            <Checkbox
                                                id={fieldId}
                                                className="mt-0.5"
                                                checked={checked}
                                                onCheckedChange={() =>
                                                    togglePermission(
                                                        permission.key,
                                                    )
                                                }
                                            />
                                            <div className="min-w-0 flex-1">
                                                <div className="flex items-center justify-between gap-1">
                                                    <span className="truncate text-xs font-medium text-foreground">
                                                        {permission.label}
                                                    </span>
                                                </div>
                                                <code className="block truncate font-mono text-[10px] text-muted-foreground">
                                                    {permission.key}
                                                </code>
                                                <p className="mt-0.5 line-clamp-2 text-[11px] text-muted-foreground">
                                                    {permission.description}
                                                </p>
                                            </div>
                                        </label>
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
