import InputError from '@/components/input-error';
import { Input } from '@/components/ui/input';
import { Label } from '@/components/ui/label';

export type CargoVariable = {
    name: string;
    description: string;
    env_variable: string;
    default_value: string;
};

export function variableValues(
    variables: CargoVariable[],
    overrides: Record<string, string> = {},
): Record<string, string> {
    return Object.fromEntries(
        variables.map((variable) => [
            variable.env_variable,
            overrides[variable.env_variable] ?? variable.default_value,
        ]),
    );
}

export function ServerVariableFields({
    variables,
    values,
    errors,
    onChange,
}: {
    variables: CargoVariable[];
    values: Record<string, string>;
    errors: Partial<Record<string, string>>;
    onChange: (values: Record<string, string>) => void;
}) {
    if (variables.length === 0) {
        return null;
    }

    return (
        <div className="grid gap-4 sm:grid-cols-2">
            {variables.map((variable) => {
                const id = `server-variable-${variable.env_variable}`;

                return (
                    <div
                        key={variable.env_variable}
                        className="grid content-start gap-2"
                    >
                        <Label htmlFor={id}>
                            {variable.name || variable.env_variable}
                        </Label>
                        <Input
                            id={id}
                            value={values[variable.env_variable] ?? ''}
                            onChange={(event) =>
                                onChange({
                                    ...values,
                                    [variable.env_variable]: event.target.value,
                                })
                            }
                        />
                        {variable.description ? (
                            <p className="text-xs text-muted-foreground">
                                {variable.description}
                            </p>
                        ) : null}
                        <InputError
                            message={
                                errors[`variables.${variable.env_variable}`]
                            }
                        />
                    </div>
                );
            })}
        </div>
    );
}
