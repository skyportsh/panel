import { usePage } from '@inertiajs/react';
import AppLegacyLayout from '@/layouts/app/app-legacy-layout';
import AppSidebarLayout from '@/layouts/app/app-sidebar-layout';
import AppV2Layout from '@/layouts/app/app-v2-layout';
import type { AppLayoutProps } from '@/types';

const LAYOUTS = {
    sidebar: AppSidebarLayout,
    compact: AppV2Layout,
    legacy: AppLegacyLayout,
};

export default ({ children, breadcrumbs, ...props }: AppLayoutProps) => {
    const { layout } = usePage().props;
    const Layout = LAYOUTS[layout ?? 'sidebar'] ?? AppSidebarLayout;

    return (
        <Layout breadcrumbs={breadcrumbs} {...props}>
            {children}
        </Layout>
    );
};
