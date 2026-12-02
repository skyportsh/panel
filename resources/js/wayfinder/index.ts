export type QueryParams = {
    [key: string]:
        | string
        | number
        | boolean
        | (string | number)[]
        | null
        | undefined
        | QueryParams;
};

type Method = 'get' | 'post' | 'put' | 'delete' | 'patch' | 'head' | 'options';
type UrlDefaults = Record<string, unknown>;

let urlDefaults: () => UrlDefaults = () => ({});

export type RouteDefinition<TMethod extends Method | Method[]> = {
    url: string;
} & (TMethod extends Method[] ? { methods: TMethod } : { method: TMethod });

export type RouteFormDefinition<TMethod extends Method> = {
    action: string;
    method: TMethod;
};

export type RouteQueryOptions = {
    query?: QueryParams;
    mergeQuery?: QueryParams;
};

const getValue = (value: string | number | boolean) => {
    if (value === true) {
        return '1';
    }

    if (value === false) {
        return '0';
    }

    return value.toString();
};

const addNestedParams = (
    obj: QueryParams,
    prefix: string,
    params: URLSearchParams,
) => {
    Object.entries(obj).forEach(([subKey, value]) => {
        if (value === undefined) return;

        const paramKey = `${prefix}[${subKey}]`;

        if (Array.isArray(value)) {
            value.forEach((v) => params.append(`${paramKey}[]`, getValue(v)));
        } else if (value !== null && typeof value === 'object') {
            addNestedParams(value, paramKey, params);
        } else if (['string', 'number', 'boolean'].includes(typeof value)) {
            params.set(paramKey, getValue(value as string | number | boolean));
        }
    });
};

export const queryParams = (options?: RouteQueryOptions) => {
    if (!options || (!options.query && !options.mergeQuery)) {
        return '';
    }

    const query = options.query ?? options.mergeQuery;
    const includeExisting = options.mergeQuery !== undefined;

    const params = new URLSearchParams(
        includeExisting && typeof window !== 'undefined'
            ? window.location.search
            : '',
    );

    for (const key in query) {
        const queryValue = query[key];

        if (queryValue === undefined || queryValue === null) {
            params.delete(key);
            continue;
        }

        if (Array.isArray(queryValue)) {
            if (params.has(`${key}[]`)) {
                params.delete(`${key}[]`);
            }

            queryValue.forEach((value) => {
                params.append(`${key}[]`, value.toString());
            });
        } else if (typeof queryValue === 'object') {
            params.forEach((_, paramKey) => {
                if (paramKey.startsWith(`${key}[`)) {
                    params.delete(paramKey);
                }
            });

            addNestedParams(queryValue, key, params);
        } else {
            params.set(key, getValue(queryValue));
        }
    }

    const str = params.toString();

    return str.length > 0 ? `?${str}` : '';
};

export const setUrlDefaults = (params: UrlDefaults | (() => UrlDefaults)) => {
    urlDefaults = typeof params === 'function' ? params : () => params;
};

export const addUrlDefault = (
    key: string,
    value: string | number | boolean,
) => {
    const params = urlDefaults();
    params[key] = value;

    urlDefaults = () => params;
};

export const applyUrlDefaults = <T extends UrlDefaults | undefined>(
    existing: T,
): T => {
    const existingParams = { ...(existing ?? ({} as UrlDefaults)) };
    const defaultParams = urlDefaults();

    for (const key in defaultParams) {
        if (
            existingParams[key] === undefined &&
            defaultParams[key] !== undefined
        ) {
            (existingParams as Record<string, unknown>)[key] =
                defaultParams[key];
        }
    }

    return existingParams as T;
};

export const validateParameters = (
    args: Record<string, unknown> | undefined,
    optional: string[],
) => {
    const missing = optional.filter((key) => !args?.[key]);
    const expectedMissing = optional.slice(missing.length * -1);

    for (let i = 0; i < missing.length; i++) {
        if (missing[i] !== expectedMissing[i]) {
            throw Error(
                'Unexpected optional parameters missing. Unable to generate a URL.',
            );
        }
    }
};

/*
 * Route helpers for the modules `laravel wayfinder:generate` writes to `@/routes` and `@/actions`
 * (see src/support/wayfinder.rs). Each route is one `defineRoute` call that behaves like the
 * function Laravel Wayfinder generated for it.
 */

export type Arg = string | number;
export type BoundArg = Arg | { id: Arg };
export type NoArgs = [options?: RouteQueryOptions];
export type WithArgs<TArgs> = [args: TArgs, options?: RouteQueryOptions];

type FormMethod<TMethod extends Method> = TMethod extends 'get' | 'head'
    ? 'get'
    : 'post';

type ByMethod<TMethods extends Method[], TArgs extends unknown[], TResult> = {
    [K in TMethods[number]]: (...args: TArgs) => TResult;
};

export type RouteHelper<TMethods extends Method[], TArgs extends unknown[]> = ((
    ...args: TArgs
) => RouteDefinition<TMethods[0]>) & {
    definition: { methods: TMethods; url: string };
    url: (...args: TArgs) => string;
    form: ((...args: TArgs) => RouteFormDefinition<FormMethod<TMethods[0]>>) & {
        [K in TMethods[number]]: (
            ...args: TArgs
        ) => RouteFormDefinition<FormMethod<K>>;
    };
} & {
    [K in TMethods[number]]: (...args: TArgs) => RouteDefinition<K>;
};

const routeKey = (value: unknown): unknown =>
    value !== null && typeof value === 'object' && 'id' in value
        ? (value as { id: unknown }).id
        : value;

export const defineRoute = <
    TArgs extends unknown[] = NoArgs,
    const TMethods extends Method[] = Method[],
>(
    methods: TMethods,
    url: string,
    parameters: string[],
): RouteHelper<TMethods, TArgs> => {
    const optionsIndex = parameters.length === 0 ? 0 : 1;

    const buildUrl = (...args: unknown[]): string => {
        const options = args[optionsIndex] as RouteQueryOptions | undefined;

        if (parameters.length === 0) {
            return url + queryParams(options);
        }

        let given = args[0];

        if (typeof given === 'string' || typeof given === 'number') {
            given = { [parameters[0]]: given };
        } else if (Array.isArray(given)) {
            const values = given;
            given = Object.fromEntries(
                parameters.map((parameter, index) => [
                    parameter,
                    values[index],
                ]),
            );
        } else if (
            parameters.length === 1 &&
            given !== null &&
            typeof given === 'object' &&
            'id' in given &&
            !(parameters[0] in given)
        ) {
            given = { [parameters[0]]: (given as { id: unknown }).id };
        }

        const values = applyUrlDefaults(given as Record<string, unknown>);
        let path = url;

        for (const parameter of parameters) {
            const value = routeKey(values?.[parameter]);

            if (value === undefined || value === null) {
                throw new Error(
                    `Missing the [${parameter}] parameter for ${url}.`,
                );
            }

            path = path.replace(`{${parameter}}`, String(value));
        }

        return path.replace(/\/+$/, '') + queryParams(options);
    };

    const spoofedUrl = (method: Method, args: unknown[]): string => {
        if (method === 'get' || method === 'post') {
            return buildUrl(...args);
        }

        const options = (args[optionsIndex] ?? {}) as RouteQueryOptions;
        const next = [...args];
        next[optionsIndex] = {
            [options.mergeQuery ? 'mergeQuery' : 'query']: {
                _method: method.toUpperCase(),
                ...(options.query ?? options.mergeQuery ?? {}),
            },
        };

        return buildUrl(...next);
    };

    const formMethod = (method: Method) =>
        method === 'get' || method === 'head' ? 'get' : 'post';

    const route = (...args: unknown[]) => ({
        url: buildUrl(...args),
        method: methods[0],
    });
    const form = (...args: unknown[]) => ({
        action: spoofedUrl(methods[0], args),
        method: formMethod(methods[0]),
    });

    for (const method of methods) {
        Object.assign(route, {
            [method]: (...args: unknown[]) => ({
                url: buildUrl(...args),
                method,
            }),
        });
        Object.assign(form, {
            [method]: (...args: unknown[]) => ({
                action: spoofedUrl(method, args),
                method: formMethod(method),
            }),
        });
    }

    return Object.assign(route, {
        definition: { methods, url },
        url: buildUrl,
        form,
    }) as unknown as RouteHelper<TMethods, TArgs>;
};
