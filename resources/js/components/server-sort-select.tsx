import { ArrowUpDown } from 'lucide-react';
import {
    Select,
    SelectContent,
    SelectItem,
    SelectTrigger,
    SelectValue,
} from '@/components/ui/select';

export type ServerSort =
    | 'name_asc'
    | 'name_desc'
    | 'created_desc'
    | 'created_asc';

export function persistServerSort(cookieName: string, sort: ServerSort): void {
    if (typeof document === 'undefined') {
        return;
    }

    document.cookie = `${cookieName}=${sort};path=/;max-age=${60 * 60 * 24 * 365};SameSite=Lax`;
}

const SORT_OPTIONS: { value: ServerSort; label: string }[] = [
    { value: 'name_asc', label: 'Name (A–Z)' },
    { value: 'name_desc', label: 'Name (Z–A)' },
    { value: 'created_desc', label: 'Newest first' },
    { value: 'created_asc', label: 'Oldest first' },
];

export function ServerSortSelect({
    value,
    onChange,
}: {
    value: ServerSort;
    onChange: (value: ServerSort) => void;
}) {
    return (
        <Select
            value={value}
            onValueChange={(next) => onChange(next as ServerSort)}
        >
            <SelectTrigger
                aria-label="Sort servers"
                className="h-7 w-36 gap-1.5 px-2.5 text-xs data-[size=default]:h-7"
            >
                <ArrowUpDown className="h-3 w-3 shrink-0 text-muted-foreground" />
                <SelectValue />
            </SelectTrigger>
            <SelectContent align="end">
                {SORT_OPTIONS.map((option) => (
                    <SelectItem
                        key={option.value}
                        value={option.value}
                        className="text-xs"
                    >
                        {option.label}
                    </SelectItem>
                ))}
            </SelectContent>
        </Select>
    );
}
