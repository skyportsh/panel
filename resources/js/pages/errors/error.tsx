import { Head, Link, router, usePage } from '@inertiajs/react';
import { ArrowLeft, Home } from 'lucide-react';
import { ThemeInjector } from '@/components/theme-injector';
import { Button, buttonVariants } from '@/components/ui/button';
import { PlaceholderPattern } from '@/components/ui/placeholder-pattern';
import { home } from '@/routes';

/**
 * The Rust panel renders errors through Inertia's error page, which passes
 * `error: { status, message }` beside the shared props; the PHP panel passed
 * `status`, `appName`, `path` and `method` directly.
 */
type Props = {
    status?: number;
    error?: { status: number; message?: string } | null;
    name?: string | null;
    appName?: string | null;
    path?: string | null;
    method?: string | null;
};

type ErrorMeta = {
    reason: string;
    title: string;
    description: string;
};

const errorMeta: Record<number, ErrorMeta> = {
    403: {
        reason: 'Forbidden',
        title: 'You shall not pass',
        description:
            "You don't have access to this resource. If you think that's a mistake, ask the server owner or an administrator.",
    },
    404: {
        reason: 'Not Found',
        title: 'Nothing lives here',
        description:
            "This page or server doesn't exist — it may have been deleted, moved, or the link is wrong.",
    },
    405: {
        reason: 'Method Not Allowed',
        title: 'Method not allowed',
        description:
            'This request method is not supported for this route. Go back or return to the dashboard and try again.',
    },
    500: {
        reason: 'Internal Server Error',
        title: 'Something broke on our side',
        description:
            'The panel hit an unexpected error. Try again in a moment — if it keeps happening, check the logs.',
    },
    503: {
        reason: 'Service Unavailable',
        title: 'Back in a moment',
        description:
            'The panel is temporarily unavailable, most likely for maintenance. Check back shortly.',
    },
};

const fallbackMeta: ErrorMeta = {
    reason: 'Error',
    title: 'Something went wrong',
    description: 'An unexpected error occurred while processing your request.',
};

const hatchedDigitsStyle = {
    backgroundImage:
        'repeating-linear-gradient(-45deg, var(--brand) 0 1.5px, transparent 1.5px 7px)',
    WebkitBackgroundClip: 'text',
    backgroundClip: 'text',
    color: 'transparent',
    WebkitTextStroke: '1.5px var(--brand)',
} as const;

function goBack(): void {
    if (window.history.length > 1) {
        window.history.back();

        return;
    }

    router.visit(home());
}

export default function ErrorPage(props: Props) {
    const page = usePage();
    const status = props.status ?? props.error?.status ?? 500;
    const appName = props.appName ?? props.name;
    const path = props.path ?? page.url.split('?')[0];
    const method = props.method;
    const meta = errorMeta[status] ?? fallbackMeta;

    return (
        <div className="relative flex min-h-svh flex-col overflow-hidden bg-background text-foreground">
            <Head title={`${status} · ${meta.reason}`} />
            <ThemeInjector />

            <PlaceholderPattern
                patternSize={8}
                className="pointer-events-none absolute inset-0 size-full stroke-foreground opacity-[0.06] [mask-image:radial-gradient(ellipse_at_center,black_10%,transparent_65%)]"
            />

            <header className="relative z-10 flex items-center justify-between px-6 py-5 md:px-10">
                <Link
                    href={home()}
                    className="text-base font-semibold tracking-tight text-foreground/90 transition-colors hover:text-foreground"
                >
                    {appName || 'Skyport'}
                </Link>
                <span className="font-mono text-[11px] tracking-[0.2em] text-muted-foreground uppercase">
                    HTTP {status}
                </span>
            </header>

            <main className="relative z-10 flex flex-1 items-center justify-center px-6 pb-20">
                <div className="flex w-full max-w-xl animate-in flex-col items-center text-center duration-500 fade-in slide-in-from-bottom-2">
                    <p
                        aria-hidden="true"
                        className="font-mono text-[clamp(6.5rem,24vw,13rem)] leading-none font-bold tracking-tighter select-none"
                        style={hatchedDigitsStyle}
                    >
                        {status}
                    </p>

                    <h1 className="mt-6 text-2xl font-semibold tracking-tight">
                        {meta.title}
                    </h1>
                    <p className="mt-2 max-w-md text-sm text-muted-foreground">
                        {meta.description}
                    </p>

                    <div className="mt-8 flex flex-wrap items-center justify-center gap-2">
                        <Link href={home()} className={buttonVariants()}>
                            <Home className="h-4 w-4" />
                            Back to Dashboard
                        </Link>
                        <Button
                            type="button"
                            variant="outline"
                            onClick={goBack}
                        >
                            <ArrowLeft className="h-4 w-4" />
                            Go back
                        </Button>
                    </div>

                    {path ? (
                        <div className="mt-12 w-full max-w-md rounded-md bg-sidebar p-1 text-left">
                            <div className="space-y-1.5 rounded-md border border-sidebar-accent bg-background px-4 py-3 font-mono text-xs">
                                <div className="flex min-w-0 items-center gap-2 text-muted-foreground">
                                    <span className="text-brand">$</span>
                                    <span>{method ?? 'GET'}</span>
                                    <span
                                        className="truncate text-foreground"
                                        title={path}
                                    >
                                        {path}
                                    </span>
                                </div>
                                <div className="flex items-center gap-2 text-muted-foreground">
                                    <span className="text-brand">→</span>
                                    <span>
                                        {status} {meta.reason}
                                    </span>
                                </div>
                            </div>
                        </div>
                    ) : null}
                </div>
            </main>
        </div>
    );
}
