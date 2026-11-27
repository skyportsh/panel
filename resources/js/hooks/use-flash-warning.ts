import { usePage } from '@inertiajs/react';
import { useEffect, useRef } from 'react';
import { toast } from '@/components/ui/sonner';

export function useFlashWarning(): void {
    const { flash } = usePage().props;
    const lastHandledFlash = useRef<typeof flash | undefined>(undefined);

    useEffect(() => {
        if (!flash?.warning || lastHandledFlash.current === flash) {
            return;
        }

        lastHandledFlash.current = flash;
        toast.error(flash.warning);
    }, [flash]);
}
