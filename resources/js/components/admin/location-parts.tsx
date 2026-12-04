import InputError from '@/components/input-error';
import { CountryFlagOption } from '@/components/country-flag';
import { Input } from '@/components/ui/input';
import { Label } from '@/components/ui/label';
import {
    Select,
    SelectContent,
    SelectItem,
    SelectTrigger,
} from '@/components/ui/select';
import { countryFlags } from '@/data/country-flags';
import { cn } from '@/lib/utils';

export type LocationFormData = {
    name: string;
    country: string;
};

const countryOptions = countryFlags
    .map((country) => country.name)
    .toSorted((left, right) => left.localeCompare(right));

function CountrySelect({
    value,
    onChange,
}: {
    value: string;
    onChange: (value: string) => void;
}) {
    return (
        <Select value={value} onValueChange={onChange}>
            <SelectTrigger className="w-full">
                <span
                    className={cn(
                        'truncate',
                        !value && 'text-muted-foreground',
                    )}
                >
                    {value || 'Choose a country'}
                </span>
            </SelectTrigger>
            <SelectContent>
                {countryOptions.map((country) => (
                    <SelectItem key={country} value={country}>
                        <CountryFlagOption countryName={country} />
                    </SelectItem>
                ))}
            </SelectContent>
        </Select>
    );
}

export function LocationFormFields({
    data,
    setData,
    errors,
}: {
    data: LocationFormData;
    setData: <K extends keyof LocationFormData>(
        key: K,
        value: LocationFormData[K],
    ) => void;
    errors: Partial<Record<keyof LocationFormData, string>>;
}) {
    return (
        <div className="grid gap-4">
            <div className="grid gap-2">
                <Label htmlFor="location-name">Name</Label>
                <Input
                    id="location-name"
                    value={data.name}
                    onChange={(event) => setData('name', event.target.value)}
                    placeholder="Frankfurt"
                    required
                />
                <InputError message={errors.name} />
            </div>

            <div className="grid gap-2">
                <Label>Country</Label>
                <CountrySelect
                    value={data.country}
                    onChange={(value) => setData('country', value)}
                />
                <InputError message={errors.country} />
            </div>
        </div>
    );
}
