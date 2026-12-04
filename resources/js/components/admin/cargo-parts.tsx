export type CargoVariable = {
    name: string;
    description: string;
    env_variable: string;
    default_value: string;
    user_viewable: boolean;
    user_editable: boolean;
    rules: string;
    field_type: string;
};

export type CargoDefinition = {
    _comment: string;
    meta: {
        version: string;
        source: string;
        source_format: 'native' | 'pterodactyl';
        update_url?: string | null;
    };
    exported_at: string;
    name: string;
    author: string;
    description: string;
    features: string[];
    docker_images: Record<string, string>;
    file_denylist: string[];
    startup: string;
    config: {
        files: string;
        startup: string;
        logs: string;
        stop: string;
    };
    scripts: {
        installation: {
            script: string;
            container: string;
            entrypoint: string;
        };
    };
    variables: CargoVariable[];
};

export type AdminCargo = {
    id: number;
    cargo_bay_id: number | null;
    name: string;
    slug: string;
    author: string;
    description: string;
    source_type: 'native' | 'pterodactyl';
    cargofile: string;
    definition: CargoDefinition;
    requires_privileged: boolean;
    docker_images_count: number;
    variables_count: number;
    created_at: string;
    updated_at: string;
};

export function sourceLabel(sourceType: AdminCargo['source_type']): string {
    return sourceType === 'pterodactyl' ? 'Pterodactyl egg' : 'Skyport Cargo';
}

export function stringifyCargofile(definition: CargoDefinition): string {
    return JSON.stringify(definition, null, 4);
}

export function JsonEditor({
    id,
    value,
    onChange,
    placeholder,
}: {
    id: string;
    value: string;
    onChange: (value: string) => void;
    placeholder?: string;
}) {
    return (
        <textarea
            id={id}
            value={value}
            onChange={(event) => onChange(event.target.value)}
            placeholder={placeholder}
            className="min-h-80 w-full rounded-lg border border-input bg-background px-3 py-2 font-mono text-xs text-foreground shadow-xs outline-none transition-[color,box-shadow] focus-visible:border-ring focus-visible:ring-ring/50 focus-visible:ring-[3px]"
            spellCheck={false}
        />
    );
}
