import type { ServerAccess } from '@/lib/server-permissions';
import type { Auth } from '@/types/auth';

declare module '@inertiajs/core' {
    export interface InertiaConfig {
        sharedPageProps: {
            name: string;
            auth: Auth;
            flash?: {
                info?: string | null;
                success?: string | null;
                warning?: string | null;
            };
            sidebarOpen: boolean;
            layout?: 'sidebar' | 'compact' | 'legacy';
            impersonating: boolean;
            serverAccess?: ServerAccess | null;
            [key: string]: unknown;
        };
    }
}
