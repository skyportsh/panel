import { websocket as websocketCredentialsRoute } from '@/routes/client/servers';

export type ServerWebsocketCredentials = {
    expires_at: string;
    socket: string;
    token: string;
};

export type ServerSocketPayload = {
    event: string;
    args?: unknown[];
};

export const SOCKET_EVENT_AUTH_SUCCESS = 'auth success';
export const SOCKET_EVENT_TOKEN_EXPIRING = 'token expiring';
export const SOCKET_EVENT_TOKEN_EXPIRED = 'token expired';
export const SOCKET_EVENT_JWT_ERROR = 'jwt error';

/**
 * How many times a "jwt error" is answered with a freshly fetched token before
 * the failure is surfaced instead of looping.
 */
const MAX_JWT_ERROR_RETRIES = 1;

export async function fetchServerWebsocketCredentials(
    serverId: number,
): Promise<ServerWebsocketCredentials> {
    const response = await fetch(websocketCredentialsRoute.url(serverId), {
        headers: {
            Accept: 'application/json',
            'X-Requested-With': 'XMLHttpRequest',
        },
    });

    if (!response.ok) {
        throw new Error(
            `Failed to fetch websocket credentials for server ${serverId}.`,
        );
    }

    const payload = (await response.json()) as {
        data: ServerWebsocketCredentials;
    };

    return payload.data;
}

export function sendSocketAuth(socket: WebSocket, token: string): void {
    if (socket.readyState !== WebSocket.OPEN) {
        return;
    }

    socket.send(JSON.stringify({ event: 'auth', args: [token] }));
}

type SocketAuthLifecycleOptions = {
    serverId: number;
    socket: WebSocket;
    /**
     * Called when authentication keeps failing (repeated "jwt error") or a
     * fresh token cannot be obtained after expiry. The socket is closed by
     * the caller-provided handler's choice; the lifecycle stops retrying.
     */
    onAuthFailed: (message: string) => void;
};

export type SocketAuthLifecycle = {
    /**
     * Handle token lifecycle events. Returns true when the payload was a
     * token lifecycle event and has been consumed.
     */
    handle: (payload: ServerSocketPayload) => boolean;
    /** Whether the socket has authenticated at least once. */
    hasAuthenticated: () => boolean;
    dispose: () => void;
};

/**
 * Keep a daemon websocket authenticated for its whole lifetime: re-auth on
 * "token expiring" / "token expired" with a fresh panel token on the same
 * socket, and retry "jwt error" once before surfacing the failure.
 */
export function createSocketAuthLifecycle({
    serverId,
    socket,
    onAuthFailed,
}: SocketAuthLifecycleOptions): SocketAuthLifecycle {
    let disposed = false;
    let refreshing = false;
    let authenticated = false;
    let jwtErrorRetries = 0;

    const reauthenticate = async (closeOnFailure: boolean): Promise<void> => {
        if (refreshing || disposed) {
            return;
        }

        refreshing = true;

        try {
            const credentials = await fetchServerWebsocketCredentials(serverId);

            if (!disposed) {
                sendSocketAuth(socket, credentials.token);
            }
        } catch {
            if (!disposed && closeOnFailure) {
                socket.close();
            }
        } finally {
            refreshing = false;
        }
    };

    return {
        handle: (payload) => {
            switch (payload.event) {
                case SOCKET_EVENT_AUTH_SUCCESS: {
                    authenticated = true;
                    jwtErrorRetries = 0;

                    return false;
                }
                case SOCKET_EVENT_TOKEN_EXPIRING: {
                    void reauthenticate(false);

                    return true;
                }
                case SOCKET_EVENT_TOKEN_EXPIRED: {
                    void reauthenticate(true);

                    return true;
                }
                case SOCKET_EVENT_JWT_ERROR: {
                    if (jwtErrorRetries < MAX_JWT_ERROR_RETRIES) {
                        jwtErrorRetries += 1;
                        void reauthenticate(true);

                        return true;
                    }

                    onAuthFailed(
                        String(payload.args?.[0] ?? 'Authentication failed.'),
                    );

                    return true;
                }
                default: {
                    return false;
                }
            }
        },
        hasAuthenticated: () => authenticated,
        dispose: () => {
            disposed = true;
        },
    };
}
