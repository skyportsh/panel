import { ChevronUpDownIcon } from '@heroicons/react/20/solid';
import { Link, usePage } from '@inertiajs/react';
import { useEffect, useState } from 'react';
import { Avatar, AvatarFallback, AvatarImage } from '@/components/ui/avatar';
import {
    DropdownMenu,
    DropdownMenuContent,
    DropdownMenuTrigger,
} from '@/components/ui/dropdown-menu';
import { UserMenuContent } from '@/components/user-menu-content';
import { useInitials } from '@/hooks/use-initials';
import { cn } from '@/lib/utils';
import { home } from '@/routes';

function useScrolled(threshold = 4): boolean {
    const [scrolled, setScrolled] = useState(false);

    useEffect(() => {
        const update = () => setScrolled(window.scrollY > threshold);

        update();
        window.addEventListener('scroll', update, { passive: true });

        return () => window.removeEventListener('scroll', update);
    }, [threshold]);

    return scrolled;
}

/** The compact user pill; it opens the same menu as the classic sidebar. */
function UserBadge() {
    const { auth } = usePage().props;
    const user = auth.user;
    const getInitials = useInitials();

    return (
        <DropdownMenu>
            <DropdownMenuTrigger asChild>
                <button
                    type="button"
                    data-test="sidebar-menu-button"
                    className="group flex h-8 items-center gap-1.5 rounded-lg bg-foreground/[0.06] py-0.5 pr-2 pl-0.5 text-sm transition-colors hover:bg-foreground/[0.1] focus-visible:ring-2 focus-visible:ring-ring/60 focus-visible:outline-none data-[state=open]:bg-foreground/[0.1]"
                >
                    <Avatar className="size-7 rounded-md">
                        <AvatarImage src={user.avatar} alt={user.name} />
                        <AvatarFallback className="rounded-md bg-foreground/10 text-[0.625rem] font-semibold text-foreground">
                            {getInitials(user.name)}
                        </AvatarFallback>
                    </Avatar>
                    <span className="hidden max-w-[9rem] truncate font-medium sm:block">
                        {user.name}
                    </span>
                    <ChevronUpDownIcon className="size-4 text-muted-foreground transition-colors group-hover:text-foreground" />
                </button>
            </DropdownMenuTrigger>
            <DropdownMenuContent
                className="min-w-56 rounded-lg"
                align="end"
                sideOffset={8}
            >
                <UserMenuContent user={user} />
            </DropdownMenuContent>
        </DropdownMenu>
    );
}

/** The transparent top bar: the brand on the left, the user on the right. */
export function TopNav() {
    const { name } = usePage().props;
    const scrolled = useScrolled();

    return (
        <header
            className={cn(
                'sticky top-0 z-40 flex h-14 shrink-0 items-center gap-3 px-4 transition-[background-color,box-shadow] duration-300 md:px-5',
                scrolled
                    ? 'bg-background/70 shadow-[0_1px_0_0_var(--border)] backdrop-blur-xl'
                    : 'bg-transparent',
            )}
        >
            <div className="flex min-w-0 flex-1 items-center gap-2.5">
                <Link
                    href={home()}
                    prefetch
                    cacheFor="1m"
                    className="rounded-lg text-[1.0625rem] font-semibold tracking-tight focus-visible:ring-2 focus-visible:ring-ring/60 focus-visible:outline-none"
                >
                    {name}
                </Link>
            </div>

            <UserBadge />
        </header>
    );
}
