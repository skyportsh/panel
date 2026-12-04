import { useEffect, useMemo, useState } from 'react';
import { toast } from '@/components/ui/sonner';
import {
    hasServerPermission,
    type ServerAccess,
} from '@/lib/server-permissions';
import {
    powerActionsForState,
    type ServerRuntimeState,
} from '@/lib/server-runtime';
import { power as powerServer } from '@/routes/client/servers';
import type { SidebarServer } from '@/hooks/use-app-navigation';

export type ServerPowerSignal = 'kill' | 'restart' | 'start' | 'stop';

function csrfToken(): string {
    const token = document
        .querySelector('meta[name="csrf-token"]')
        ?.getAttribute('content');

    if (!token) {
        throw new Error('CSRF token not found.');
    }

    return token;
}

export function powerActionLabel(signal: ServerPowerSignal): string {
    switch (signal) {
        case 'kill':
            return 'Kill';
        case 'restart':
            return 'Restart';
        case 'start':
            return 'Start';
        case 'stop':
            return 'Stop';
    }
}

function optimisticStatusForSignal(
    signal: ServerPowerSignal,
    currentStatus: string,
): ServerRuntimeState {
    switch (signal) {
        case 'kill':
            return 'offline';
        case 'restart':
            return 'restarting';
        case 'start':
            return 'starting';
        case 'stop':
            return currentStatus === 'running' ? 'stopping' : 'offline';
    }
}

/** The server's runtime state, which power actions the user may send, and a sender. */
export function useServerPower(
    server: SidebarServer,
    serverAccess?: ServerAccess | null,
) {
    const [runtimeState, setRuntimeState] = useState(
        server.status ?? 'offline',
    );
    const [submittingAction, setSubmittingAction] =
        useState<ServerPowerSignal | null>(null);

    useEffect(() => {
        setRuntimeState(server.status ?? 'offline');
        setSubmittingAction(null);
    }, [server.id, server.status]);

    const availability = useMemo(
        () => powerActionsForState(runtimeState),
        [runtimeState],
    );

    const allowed = {
        start: hasServerPermission(serverAccess, 'control.start'),
        restart: hasServerPermission(serverAccess, 'control.restart'),
        stop: hasServerPermission(serverAccess, 'control.stop'),
        kill: hasServerPermission(serverAccess, 'control.kill'),
    } satisfies Record<ServerPowerSignal, boolean>;

    const sendPowerSignal = async (signal: ServerPowerSignal) => {
        if (submittingAction !== null) {
            return;
        }

        setSubmittingAction(signal);

        try {
            const response = await fetch(powerServer.url(server.id), {
                method: 'POST',
                headers: {
                    Accept: 'application/json',
                    'Content-Type': 'application/json',
                    'X-CSRF-TOKEN': csrfToken(),
                    'X-Requested-With': 'XMLHttpRequest',
                },
                body: JSON.stringify({ signal }),
            });

            const payload = (await response.json().catch(() => null)) as {
                message?: string;
            } | null;

            if (!response.ok) {
                throw new Error(
                    payload?.message || 'The power action could not be sent.',
                );
            }

            setRuntimeState(optimisticStatusForSignal(signal, runtimeState));
            toast.success(`${powerActionLabel(signal)} signal sent.`);
        } catch (error) {
            const message =
                error instanceof Error
                    ? error.message
                    : 'The power action could not be sent.';

            toast.error(message);
        } finally {
            setSubmittingAction(null);
        }
    };

    return {
        runtimeState,
        availability,
        allowed,
        hasAnyPower:
            allowed.start || allowed.restart || allowed.stop || allowed.kill,
        submittingAction,
        sendPowerSignal,
    };
}
