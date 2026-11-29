import { Head, Link, usePage } from '@inertiajs/react';
import {
    Check,
    Copy,
    Download,
    KeyRound,
    Lock,
    Search,
    Server,
    ShieldCheck,
    Zap,
} from 'lucide-react';
import { useMemo, useState } from 'react';
import type { ApiPermissionGroup } from '@/components/api/permission-matrix';
import Heading from '@/components/heading';
import { ThemeInjector } from '@/components/theme-injector';
import { Button, buttonVariants } from '@/components/ui/button';
import { Input } from '@/components/ui/input';
import { PlaceholderPattern } from '@/components/ui/placeholder-pattern';
import { SlidingTabs } from '@/components/ui/sliding-tabs';
import type { Tab } from '@/components/ui/sliding-tabs';
import { toast } from '@/components/ui/sonner';
import { useClipboard } from '@/hooks/use-clipboard';
import AppLayout from '@/layouts/app-layout';
import SettingsLayout from '@/layouts/settings/layout';
import { cn } from '@/lib/utils';
import { home, login } from '@/routes';
import { index as settingsApiKeys } from '@/routes/api-keys';
import { api as apiDocsRoute } from '@/routes/docs';
import type { BreadcrumbItem } from '@/types';

type EndpointDoc = {
    method: string;
    path: string;
    tag: string;
    scope: 'public' | 'client' | 'application';
    operationId: string;
    summary: string;
    description: string;
    permission: string | null;
    status: number;
    queryParams: Array<{ name: string; type: string; description: string }>;
    requestExample: Record<string, unknown> | null;
    responseExample: Record<string, unknown> | null;
};

type Props = {
    appName: string;
    baseUrl: string;
    openApiUrl: string;
    version: string;
    protocolVersion: string | number;
    rateLimits: {
        client: number;
        application: number;
        unauthenticated: number;
        max_custom: number;
    };
    paginationConfig: {
        default_per_page: number;
        max_per_page: number;
    };
    endpoints: EndpointDoc[];
    permissionGroups: {
        client: ApiPermissionGroup[];
        application: ApiPermissionGroup[];
    };
    prefixes: {
        client: string;
        application: string;
    };
};

const breadcrumbs: BreadcrumbItem[] = [
    {
        title: 'API Documentation',
        href: apiDocsRoute.url(),
    },
];

const docTabs: Tab[] = [
    { id: 'overview', label: 'Overview & Auth' },
    { id: 'permissions', label: 'Permissions' },
    { id: 'scale', label: 'Large Infra & Perf' },
    { id: 'reference', label: 'Endpoint Reference' },
];

function methodBadgeStyle(method: string): string {
    switch (method.toUpperCase()) {
        case 'GET':
            return 'bg-emerald-500/10 text-emerald-500';
        case 'POST':
            return 'bg-sky-500/10 text-sky-500';
        case 'PATCH':
        case 'PUT':
            return 'bg-amber-500/10 text-amber-500';
        case 'DELETE':
            return 'bg-red-500/10 text-red-500';
        default:
            return 'bg-muted text-muted-foreground';
    }
}

function buildCurlExample(baseUrl: string, endpoint: EndpointDoc): string {
    const tokenPlaceholder =
        endpoint.scope === 'application'
            ? 'skp_a_IDENTIFIER_SECRET'
            : endpoint.scope === 'client'
              ? 'skp_c_IDENTIFIER_SECRET'
              : null;

    const lines = [`curl -X ${endpoint.method} "${baseUrl}${endpoint.path}"`];

    if (tokenPlaceholder !== null) {
        lines.push(`  -H "Authorization: Bearer ${tokenPlaceholder}"`);
    }

    lines.push('  -H "Accept: application/json"');

    if (endpoint.requestExample !== null) {
        lines.push('  -H "Content-Type: application/json"');
        lines.push(
            `  -d '${JSON.stringify(endpoint.requestExample, null, 0)}'`,
        );
    }

    return lines.join(' \\\n');
}

function CopySnippetButton({ text, label }: { text: string; label?: string }) {
    const [, copy] = useClipboard();
    const [copied, setCopied] = useState(false);

    const handleCopy = async () => {
        if (await copy(text)) {
            setCopied(true);
            toast.success('Copied to clipboard.');
            setTimeout(() => setCopied(false), 1800);
        }
    };

    return (
        <Button
            type="button"
            variant="ghost"
            size="sm"
            className="h-7 gap-1.5 text-xs text-muted-foreground"
            onClick={handleCopy}
        >
            {copied ? (
                <Check className="h-3.5 w-3.5 text-emerald-500" />
            ) : (
                <Copy className="h-3.5 w-3.5" />
            )}
            {label ?? (copied ? 'Copied' : 'Copy')}
        </Button>
    );
}

export default function ApiDocumentation({
    appName,
    baseUrl,
    openApiUrl,
    version,
    protocolVersion,
    rateLimits,
    paginationConfig,
    endpoints,
    permissionGroups,
    prefixes,
}: Props) {
    const page = usePage();
    const isAuthenticated = Boolean(
        (page.props as { auth?: { user?: unknown } }).auth?.user,
    );

    const [activeTab, setActiveTab] = useState('overview');
    const [scopeFilter, setScopeFilter] = useState<
        'all' | 'client' | 'application' | 'public'
    >('all');
    const [search, setSearch] = useState('');
    const [selectedOperation, setSelectedOperation] = useState<string>(
        endpoints[0]?.operationId ?? '',
    );

    const filteredEndpoints = useMemo(() => {
        const term = search.trim().toLowerCase();

        return endpoints.filter((endpoint) => {
            if (scopeFilter !== 'all' && endpoint.scope !== scopeFilter) {
                return false;
            }

            if (!term) {
                return true;
            }

            return (
                endpoint.path.toLowerCase().includes(term) ||
                endpoint.summary.toLowerCase().includes(term) ||
                endpoint.tag.toLowerCase().includes(term) ||
                (endpoint.permission ?? '').toLowerCase().includes(term)
            );
        });
    }, [endpoints, scopeFilter, search]);

    const groupedEndpoints = useMemo(() => {
        const map = new Map<string, EndpointDoc[]>();

        for (const endpoint of filteredEndpoints) {
            const list = map.get(endpoint.tag) ?? [];
            list.push(endpoint);
            map.set(endpoint.tag, list);
        }

        return Array.from(map.entries());
    }, [filteredEndpoints]);

    const activeEndpoint = useMemo(
        () =>
            filteredEndpoints.find(
                (item) => item.operationId === selectedOperation,
            ) ??
            filteredEndpoints[0] ??
            null,
        [filteredEndpoints, selectedOperation],
    );

    const formattedVersion = String(version).startsWith('v')
        ? String(version)
        : `v${version}`;
    const versionSummary =
        String(protocolVersion) === String(version)
            ? formattedVersion
            : `${formattedVersion} · protocol v${protocolVersion}`;

    const content = (
        <div
            className={
                isAuthenticated ? 'space-y-6' : 'space-y-6 px-4 py-6'
            }
        >
            <div className="flex flex-wrap items-start justify-between gap-4">
                <Heading
                    title="Skyport REST API Documentation"
                    description={`OpenAPI 3.1.0 reference for ${appName} (${versionSummary}) — ${endpoints.length} endpoints across Client and Application scopes.`}
                />

                <div className="flex flex-wrap items-center gap-2">
                    <a
                        href={openApiUrl}
                        target="_blank"
                        rel="noreferrer"
                        className={cn(
                            buttonVariants({ variant: 'outline', size: 'sm' }),
                        )}
                    >
                        <Download className="h-3.5 w-3.5" />
                        OpenAPI 3.1 JSON
                    </a>
                    {isAuthenticated ? (
                        <Link
                            href={settingsApiKeys.url()}
                            className={cn(buttonVariants({ size: 'sm' }))}
                        >
                            <KeyRound className="h-3.5 w-3.5" />
                            Manage API Keys
                        </Link>
                    ) : null}
                </div>
            </div>

            <div className="grid gap-4 md:grid-cols-3">
                <div className="flex h-full flex-col gap-1 rounded-md bg-sidebar p-1">
                    <div className="rounded-md border border-sidebar-accent bg-background p-4">
                        <span className="text-xs text-muted-foreground">
                            Client API Key Prefix
                        </span>
                        <p className="mt-1 font-mono text-lg font-semibold tracking-tight text-foreground">
                            {prefixes.client}...
                        </p>
                        <span className="text-xs text-muted-foreground">
                            {rateLimits.client} req/min default · User & server
                            operations
                        </span>
                    </div>
                </div>

                <div className="flex h-full flex-col gap-1 rounded-md bg-sidebar p-1">
                    <div className="rounded-md border border-sidebar-accent bg-background p-4">
                        <span className="text-xs text-muted-foreground">
                            Application API Key Prefix
                        </span>
                        <p className="mt-1 font-mono text-lg font-semibold tracking-tight text-foreground">
                            {prefixes.application}...
                        </p>
                        <span className="text-xs text-muted-foreground">
                            {rateLimits.application} req/min default · Admin
                            infrastructure control
                        </span>
                    </div>
                </div>

                <div className="flex h-full flex-col gap-1 rounded-md bg-sidebar p-1">
                    <div className="rounded-md border border-sidebar-accent bg-background p-4">
                        <span className="text-xs text-muted-foreground">
                            Pagination Bounds
                        </span>
                        <p className="mt-1 text-lg font-semibold tracking-tight text-foreground">
                            {paginationConfig.default_per_page} default /{' '}
                            {paginationConfig.max_per_page} max
                        </p>
                        <span className="text-xs text-muted-foreground">
                            Offset & O(1) cursor keyset pagination supported
                        </span>
                    </div>
                </div>
            </div>

            <SlidingTabs
                tabs={docTabs}
                active={activeTab}
                onChange={setActiveTab}
            />

            {activeTab === 'overview' ? (
                <div className="grid gap-6 lg:grid-cols-2">
                    <div className="min-w-0 rounded-md bg-sidebar p-1">
                        <div className="h-full space-y-4 rounded-md border border-sidebar-accent bg-background p-6">
                            <div className="flex items-center gap-2">
                                <Lock className="h-4 w-4 text-primary" />
                                <h2 className="text-sm font-semibold text-foreground">
                                    Bearer Token Format & Security
                                </h2>
                            </div>
                            <p className="text-xs leading-relaxed text-muted-foreground">
                                Every authenticated endpoint expects an HTTP{' '}
                                <code className="font-mono text-foreground">
                                    Authorization: Bearer &lt;token&gt;
                                </code>{' '}
                                header. Query-string tokens are strictly
                                rejected to avoid credential leakage in reverse
                                proxy logs.
                            </p>
                            <ul className="space-y-2 text-xs text-muted-foreground">
                                <li>
                                    <span className="font-medium text-foreground">
                                        Strict scope separation:
                                    </span>{' '}
                                    Client keys (
                                    <code className="font-mono">
                                        {prefixes.client}
                                    </code>
                                    ) are rejected on Application routes, and
                                    Application keys (
                                    <code className="font-mono">
                                        {prefixes.application}
                                    </code>
                                    ) require active admin privileges.
                                </li>
                                <li>
                                    <span className="font-medium text-foreground">
                                        SHA-256 hash-only storage:
                                    </span>{' '}
                                    Secrets contain 48 CSPRNG characters
                                    verified with constant-time{' '}
                                    <code className="font-mono">
                                        hash_equals
                                    </code>
                                    .
                                </li>
                                <li>
                                    <span className="font-medium text-foreground">
                                        CIDR & server allowlists:
                                    </span>{' '}
                                    Lock tokens to specific IPv4/IPv6 CIDR
                                    blocks and specific server IDs.
                                </li>
                            </ul>
                        </div>
                    </div>

                    <div className="min-w-0 rounded-md bg-sidebar p-1">
                        <div className="h-full space-y-4 rounded-md border border-sidebar-accent bg-background p-6">
                            <div className="flex items-center justify-between gap-2">
                                <h2 className="text-sm font-semibold text-foreground">
                                    Quickstart Request & Response Envelope
                                </h2>
                                <CopySnippetButton
                                    text={`curl -s "${baseUrl}/api/v1/client/servers?pagination=cursor&per_page=50" \\\n  -H "Authorization: Bearer ${prefixes.client}IDENTIFIER_SECRET" \\\n  -H "Accept: application/json"`}
                                />
                            </div>
                            <pre className="overflow-x-auto rounded-md border border-border/70 bg-muted/30 p-3 font-mono text-[11px] leading-relaxed text-foreground whitespace-pre-wrap break-all">
                                {`curl -s "${baseUrl}/api/v1/client/servers?pagination=cursor&per_page=50" \\
  -H "Authorization: Bearer ${prefixes.client}IDENTIFIER_SECRET" \\
  -H "Accept: application/json"`}
                            </pre>
                            <pre className="overflow-x-auto rounded-md border border-border/70 bg-muted/30 p-3 font-mono text-[11px] leading-relaxed text-muted-foreground">
                                {`{
  "object": "list",
  "data": [
    {
      "object": "server",
      "attributes": { "id": 1, "name": "Survival-01", "status": "running" }
    }
  ],
  "meta": {
    "pagination": {
      "mode": "cursor",
      "count": 1,
      "per_page": 50,
      "next_cursor": "eyJpZCI6MX0...",
      "has_more_pages": false
    }
  }
}`}
                            </pre>
                        </div>
                    </div>
                </div>
            ) : null}

            {activeTab === 'permissions' ? (
                <div className="space-y-6">
                    <div className="rounded-md bg-sidebar p-1">
                        <div className="rounded-md border border-sidebar-accent bg-background p-6">
                            <div className="flex items-center gap-2">
                                <ShieldCheck className="h-4 w-4 text-primary" />
                                <h2 className="text-sm font-semibold text-foreground">
                                    Effective Permission Intersection Model
                                </h2>
                            </div>
                            <p className="mt-2 text-xs leading-relaxed text-muted-foreground">
                                Unlike legacy Pterodactyl Client keys, Skyport
                                enforces fine-grained permissions on every API
                                key. When a Client API key accesses a server,
                                Skyport computes:{' '}
                                <code className="font-mono text-foreground">
                                    User/Subuser Access ∩ API Key Permissions ∩
                                    Allowed Servers ∩ Allowed IPs
                                </code>
                                . Managing API keys via API also enforces strict
                                subset checks so keys can never escalate
                                privileges.
                            </p>
                        </div>
                    </div>

                    {(
                        [
                            {
                                title: 'Client API Permissions (skp_c_)',
                                groups: permissionGroups.client,
                            },
                            {
                                title: 'Application API Permissions (skp_a_)',
                                groups: permissionGroups.application,
                            },
                        ] as const
                    ).map((section) => (
                        <div
                            key={section.title}
                            className="rounded-md bg-sidebar p-1"
                        >
                            <div className="space-y-4 rounded-md border border-sidebar-accent bg-background p-6">
                                <h3 className="text-sm font-semibold text-foreground">
                                    {section.title}
                                </h3>
                                <div className="grid gap-3 md:grid-cols-2">
                                    {section.groups.map((group) => (
                                        <div
                                            key={group.id}
                                            className="rounded-lg border border-border/70 bg-muted/20 p-3"
                                        >
                                            <p className="text-xs font-semibold text-foreground">
                                                {group.label}
                                            </p>
                                            <p className="mt-0.5 text-[11px] text-muted-foreground">
                                                {group.description}
                                            </p>
                                            <div className="mt-2.5 space-y-1.5">
                                                {group.permissions.map((p) => (
                                                    <div
                                                        key={p.key}
                                                        className="flex items-start justify-between gap-2 text-[11px]"
                                                    >
                                                        <code className="shrink-0 font-mono text-primary">
                                                            {p.key}
                                                        </code>
                                                        <span className="text-right text-muted-foreground">
                                                            {p.label}
                                                        </span>
                                                    </div>
                                                ))}
                                            </div>
                                        </div>
                                    ))}
                                </div>
                            </div>
                        </div>
                    ))}
                </div>
            ) : null}

            {activeTab === 'scale' ? (
                <div className="grid gap-6 lg:grid-cols-2">
                    <div className="min-w-0 rounded-md bg-sidebar p-1">
                        <div className="space-y-3 rounded-md border border-sidebar-accent bg-background p-6">
                            <div className="flex items-center gap-2">
                                <Zap className="h-4 w-4 text-primary" />
                                <h2 className="text-sm font-semibold text-foreground">
                                    Large Infrastructure Optimizations
                                </h2>
                            </div>
                            <ul className="space-y-2.5 text-xs text-muted-foreground">
                                <li>
                                    <span className="font-medium text-foreground">
                                        O(1) Cursor Pagination:
                                    </span>{' '}
                                    Pass{' '}
                                    <code className="font-mono">
                                        ?pagination=cursor&amp;per_page=100
                                    </code>{' '}
                                    on large inventories (10,000+ servers or
                                    allocations) to eliminate SQL{' '}
                                    <code className="font-mono">OFFSET</code>{' '}
                                    table scans.
                                </li>
                                <li>
                                    <span className="font-medium text-foreground">
                                        Cache-Aside Auth & Debounced Touching:
                                    </span>{' '}
                                    Key lookups are cached by identifier and
                                    immediately invalidated on revocation,
                                    update, or user suspension.{' '}
                                    <code className="font-mono">
                                        last_used_at
                                    </code>{' '}
                                    is debounced (60s) to avoid write lock
                                    contention.
                                </li>
                                <li>
                                    <span className="font-medium text-foreground">
                                        Selective Eager Loading:
                                    </span>{' '}
                                    Use{' '}
                                    <code className="font-mono">
                                        ?include=node,allocation
                                    </code>{' '}
                                    only when needed. Heavy sub-collections like
                                    node port pools stay separated behind
                                    paginated sub-routes.
                                </li>
                                <li>
                                    <span className="font-medium text-foreground">
                                        Rate Limiting & Octane Compatibility:
                                    </span>{' '}
                                    Per-key limiters isolate noisy tenants and
                                    emit{' '}
                                    <code className="font-mono">
                                        X-RateLimit-Limit
                                    </code>
                                    ,{' '}
                                    <code className="font-mono">
                                        X-RateLimit-Remaining
                                    </code>
                                    , and{' '}
                                    <code className="font-mono">
                                        Retry-After
                                    </code>
                                    . All API services are stateless for Laravel
                                    Octane workers.
                                </li>
                            </ul>
                        </div>
                    </div>

                    <div className="min-w-0 rounded-md bg-sidebar p-1">
                        <div className="space-y-3 rounded-md border border-sidebar-accent bg-background p-6">
                            <div className="flex items-center gap-2">
                                <Server className="h-4 w-4 text-primary" />
                                <h2 className="text-sm font-semibold text-foreground">
                                    Live Console & Stats WebSocket Flow
                                </h2>
                            </div>
                            <p className="text-xs leading-relaxed text-muted-foreground">
                                To stream console logs, send commands, or read
                                real-time CPU/memory stats, call{' '}
                                <code className="font-mono text-foreground">
                                    GET /api/v1/client/servers/{'{server}'}
                                    /websocket
                                </code>{' '}
                                first, then connect to{' '}
                                <code className="font-mono">
                                    attributes.socket
                                </code>{' '}
                                and send the auth event:
                            </p>
                            <pre className="overflow-x-auto rounded-md border border-border/70 bg-muted/30 p-3 font-mono text-[11px] text-foreground">
                                {`// 1. Connect to attributes.socket
ws.send(JSON.stringify({ event: "auth", args: [attributes.token] }));

// 2. Request console backlog and live stats
ws.send(JSON.stringify({ event: "send logs", args: [null] }));
ws.send(JSON.stringify({ event: "send stats", args: [null] }));

// 3. Send a server command (requires control.console)
ws.send(JSON.stringify({ event: "send command", args: ["say Hello!"] }));`}
                            </pre>
                        </div>
                    </div>
                </div>
            ) : null}

            {activeTab === 'reference' ? (
                <div className="grid gap-4 lg:grid-cols-[340px_1fr]">
                    {/* Left sidebar list */}
                    <div className="min-w-0 rounded-md bg-sidebar p-1">
                        <div className="space-y-3 rounded-md border border-sidebar-accent bg-background p-4">
                            <div className="relative">
                                <Search className="pointer-events-none absolute top-2.5 left-2.5 h-3.5 w-3.5 text-muted-foreground" />
                                <Input
                                    value={search}
                                    onChange={(e) => setSearch(e.target.value)}
                                    placeholder="Search endpoints or permissions..."
                                    className="h-8 pl-8 text-xs"
                                />
                            </div>

                            <div className="flex flex-wrap gap-1">
                                {(
                                    [
                                        'all',
                                        'client',
                                        'application',
                                        'public',
                                    ] as const
                                ).map((scope) => (
                                    <Button
                                        key={scope}
                                        type="button"
                                        size="sm"
                                        variant={
                                            scopeFilter === scope
                                                ? 'default'
                                                : 'ghost'
                                        }
                                        className="h-7 px-2.5 text-xs capitalize"
                                        onClick={() => setScopeFilter(scope)}
                                    >
                                        {scope}
                                    </Button>
                                ))}
                            </div>

                            <div className="max-h-[540px] space-y-4 overflow-y-auto pr-1">
                                {groupedEndpoints.map(([tag, items]) => (
                                    <div key={tag} className="space-y-1">
                                        <p className="px-1 text-[11px] font-semibold tracking-wide text-muted-foreground uppercase">
                                            {tag}
                                        </p>
                                        {items.map((endpoint) => {
                                            const active =
                                                activeEndpoint?.operationId ===
                                                endpoint.operationId;

                                            return (
                                                <button
                                                    key={endpoint.operationId}
                                                    type="button"
                                                    onClick={() =>
                                                        setSelectedOperation(
                                                            endpoint.operationId,
                                                        )
                                                    }
                                                    className={cn(
                                                        'flex w-full items-center gap-2 rounded-md px-2 py-1.5 text-left text-xs transition-colors',
                                                        active
                                                            ? 'bg-muted font-medium text-foreground'
                                                            : 'text-muted-foreground hover:bg-muted/50 hover:text-foreground',
                                                    )}
                                                >
                                                    <span
                                                        className={cn(
                                                            'w-14 shrink-0 rounded px-1.5 py-0.5 text-center font-mono text-[10px] font-semibold',
                                                            methodBadgeStyle(
                                                                endpoint.method,
                                                            ),
                                                        )}
                                                    >
                                                        {endpoint.method}
                                                    </span>
                                                    <span className="truncate">
                                                        {endpoint.summary}
                                                    </span>
                                                </button>
                                            );
                                        })}
                                    </div>
                                ))}
                            </div>
                        </div>
                    </div>

                    {/* Right detail panel */}
                    <div className="min-w-0 rounded-md bg-sidebar p-1">
                        <div className="h-full space-y-5 rounded-md border border-sidebar-accent bg-background p-6">
                            {activeEndpoint ? (
                                <>
                                    <div className="space-y-2 border-b border-border/60 pb-4">
                                        <div className="flex flex-wrap items-center gap-2">
                                            <span
                                                className={cn(
                                                    'rounded px-2 py-0.5 font-mono text-xs font-semibold',
                                                    methodBadgeStyle(
                                                        activeEndpoint.method,
                                                    ),
                                                )}
                                            >
                                                {activeEndpoint.method}
                                            </span>
                                            <code className="font-mono text-sm font-medium text-foreground">
                                                {activeEndpoint.path}
                                            </code>
                                        </div>
                                        <h2 className="text-base font-semibold text-foreground">
                                            {activeEndpoint.summary}
                                        </h2>
                                        <p className="text-xs text-muted-foreground">
                                            {activeEndpoint.description}
                                        </p>
                                        <div className="flex flex-wrap items-center gap-2 pt-1">
                                            <span className="inline-flex items-center rounded-full bg-primary/10 px-2 py-0.5 text-[11px] font-medium text-primary">
                                                Scope: {activeEndpoint.scope}
                                            </span>
                                            {activeEndpoint.permission ? (
                                                <span className="inline-flex items-center rounded-full bg-muted px-2 py-0.5 font-mono text-[11px] text-foreground">
                                                    Permission:{' '}
                                                    {activeEndpoint.permission}
                                                </span>
                                            ) : (
                                                <span className="inline-flex items-center rounded-full bg-muted px-2 py-0.5 text-[11px] text-muted-foreground">
                                                    No permission key required
                                                </span>
                                            )}
                                            <span className="inline-flex items-center rounded-full bg-muted px-2 py-0.5 font-mono text-[11px] text-muted-foreground">
                                                HTTP {activeEndpoint.status}
                                            </span>
                                        </div>
                                    </div>

                                    {activeEndpoint.queryParams.length > 0 ? (
                                        <div className="space-y-2">
                                            <h3 className="text-xs font-semibold text-foreground">
                                                Query Parameters
                                            </h3>
                                            <div className="divide-y divide-border/50 rounded-lg border border-border/70">
                                                {activeEndpoint.queryParams.map(
                                                    (param) => (
                                                        <div
                                                            key={param.name}
                                                            className="flex flex-wrap items-center justify-between gap-2 px-3 py-2 text-xs"
                                                        >
                                                            <div>
                                                                <code className="font-mono text-primary">
                                                                    {param.name}
                                                                </code>{' '}
                                                                <span className="text-[11px] text-muted-foreground">
                                                                    (
                                                                    {param.type}
                                                                    )
                                                                </span>
                                                            </div>
                                                            <span className="text-muted-foreground">
                                                                {
                                                                    param.description
                                                                }
                                                            </span>
                                                        </div>
                                                    ),
                                                )}
                                            </div>
                                        </div>
                                    ) : null}

                                    {activeEndpoint.requestExample ? (
                                        <div className="space-y-2">
                                            <div className="flex items-center justify-between">
                                                <h3 className="text-xs font-semibold text-foreground">
                                                    Example Request Body
                                                </h3>
                                                <CopySnippetButton
                                                    text={JSON.stringify(
                                                        activeEndpoint.requestExample,
                                                        null,
                                                        2,
                                                    )}
                                                />
                                            </div>
                                            <pre className="overflow-x-auto rounded-md border border-border/70 bg-muted/30 p-3 font-mono text-[11px] text-foreground">
                                                {JSON.stringify(
                                                    activeEndpoint.requestExample,
                                                    null,
                                                    2,
                                                )}
                                            </pre>
                                        </div>
                                    ) : null}

                                    <div className="space-y-2">
                                        <div className="flex items-center justify-between">
                                            <h3 className="text-xs font-semibold text-foreground">
                                                cURL Example
                                            </h3>
                                            <CopySnippetButton
                                                text={buildCurlExample(
                                                    baseUrl,
                                                    activeEndpoint,
                                                )}
                                            />
                                        </div>
                                        <pre className="overflow-x-auto rounded-md border border-border/70 bg-muted/30 p-3 font-mono text-[11px] text-foreground">
                                            {buildCurlExample(
                                                baseUrl,
                                                activeEndpoint,
                                            )}
                                        </pre>
                                    </div>
                                </>
                            ) : (
                                <div className="rounded-xl border border-dashed border-sidebar-border/70 px-4 py-8 text-center text-xs text-muted-foreground">
                                    No endpoints match your filter.
                                </div>
                            )}
                        </div>
                    </div>
                </div>
            ) : null}
        </div>
    );

    if (isAuthenticated) {
        return (
            <AppLayout breadcrumbs={breadcrumbs}>
                <Head title="API Documentation" />
                <SettingsLayout
                    contentClassName="min-w-0 max-w-none"
                    sectionClassName="max-w-none space-y-6"
                >
                    {content}
                </SettingsLayout>
            </AppLayout>
        );
    }

    return (
        <div className="relative min-h-svh bg-background text-foreground">
            <Head title="API Documentation" />
            <ThemeInjector />
            <PlaceholderPattern
                patternSize={8}
                className="pointer-events-none fixed inset-0 size-full stroke-foreground opacity-[0.03]"
            />
            <header className="relative z-10 border-b border-border/60 bg-background/80 px-6 py-4 backdrop-blur">
                <div className="mx-auto flex max-w-7xl items-center justify-between">
                    <Link
                        href={home()}
                        className="text-sm font-semibold tracking-tight text-foreground"
                    >
                        {appName} · API Reference
                    </Link>
                    <Link
                        href={login()}
                        className={cn(
                            buttonVariants({ variant: 'outline', size: 'sm' }),
                        )}
                    >
                        Sign in
                    </Link>
                </div>
            </header>
            <main className="relative z-10 mx-auto max-w-7xl">{content}</main>
        </div>
    );
}
