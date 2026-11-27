<?php

namespace App\Support;

use App\Models\Cargo;
use Illuminate\Support\Str;
use Illuminate\Validation\Validator;

/**
 * Per-server values for the variables declared by a cargo. Only the values that
 * differ from the cargo defaults are stored, so default changes keep applying.
 */
class ServerVariables
{
    /**
     * @return array<string, array<int, string>>
     */
    public static function rules(?Cargo $cargo): array
    {
        $rules = [];

        foreach (self::definitions($cargo) as $key => $variable) {
            $variableRules = self::parseRules((string) ($variable['rules'] ?? ''));

            if (! in_array('required', $variableRules, true)) {
                $variableRules[] = 'nullable';
            }

            $rules["variables.{$key}"] = array_values(array_unique(['sometimes', ...$variableRules]));
        }

        return $rules;
    }

    /**
     * @return array<string, string>
     */
    public static function attributes(?Cargo $cargo): array
    {
        $attributes = [];

        foreach (self::definitions($cargo) as $key => $variable) {
            $attributes["variables.{$key}"] = ($variable['name'] ?? '') ?: $key;
        }

        return $attributes;
    }

    /**
     * @param  array<string, mixed>  $values
     * @return array<string, string>
     */
    public static function overrides(?Cargo $cargo, array $values): array
    {
        $overrides = [];

        foreach (self::definitions($cargo) as $key => $variable) {
            if (! array_key_exists($key, $values)) {
                continue;
            }

            $value = (string) ($values[$key] ?? '');

            if ($value !== (string) ($variable['default_value'] ?? '')) {
                $overrides[$key] = $value;
            }
        }

        return $overrides;
    }

    /**
     * The cargo variables, with the server values in place of the defaults.
     *
     * @param  array<string, string>|null  $values
     * @return array<int, array<string, mixed>>
     */
    public static function resolve(?Cargo $cargo, ?array $values): array
    {
        return array_map(function (array $variable) use ($values): array {
            $key = $variable['env_variable'] ?? '';

            if (isset($values[$key])) {
                $variable['default_value'] = (string) $values[$key];
            }

            return $variable;
        }, $cargo?->variables ?? []);
    }

    /**
     * @return array<string, array<string, mixed>>
     */
    protected static function definitions(?Cargo $cargo): array
    {
        return collect($cargo?->variables ?? [])
            ->filter(fn (array $variable): bool => preg_match('/^[A-Za-z_]\w*$/', $variable['env_variable'] ?? '') === 1)
            ->keyBy('env_variable')
            ->all();
    }

    /**
     * Splits a pipe separated rule string without breaking regular expressions
     * that contain pipes. Rules unknown to the validator are ignored.
     *
     * @return array<int, string>
     */
    protected static function parseRules(string $rules): array
    {
        $parsed = [];
        $pending = null;

        foreach (explode('|', $rules) as $segment) {
            $rule = $pending === null ? trim($segment) : "{$pending}|{$segment}";

            if (preg_match('/^(not_)?regex:/', $rule) && ! preg_match('/^(?:not_)?regex:(.).*\1[a-zA-Z]*$/s', $rule)) {
                $pending = $rule;

                continue;
            }

            $pending = null;
            $name = Str::studly(Str::before($rule, ':'));

            if ($name !== '' && method_exists(Validator::class, "validate{$name}")) {
                $parsed[] = $rule;
            }
        }

        return $parsed;
    }
}
