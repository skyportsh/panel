import { confirmation } from '@/routes/password';
import { store as storePasswordConfirmation } from '@/routes/password/confirm';

function csrfToken(): string {
    return (
        document.querySelector<HTMLMetaElement>('meta[name="csrf-token"]')
            ?.content ?? ''
    );
}

/**
 * Whether the current session confirmed its password recently enough to
 * pass Laravel's `password.confirm` middleware.
 */
export async function passwordIsConfirmed(): Promise<boolean> {
    const response = await fetch(confirmation.url(), {
        credentials: 'same-origin',
        headers: { Accept: 'application/json' },
    });

    if (!response.ok) {
        return false;
    }

    const payload = (await response.json().catch(() => ({}))) as {
        confirmed?: boolean;
    };

    return payload.confirmed === true;
}

export async function confirmPassword(password: string): Promise<void> {
    const response = await fetch(storePasswordConfirmation.url(), {
        body: JSON.stringify({ password }),
        credentials: 'same-origin',
        headers: {
            Accept: 'application/json',
            'Content-Type': 'application/json',
            'X-CSRF-TOKEN': csrfToken(),
        },
        method: 'POST',
    });

    if (!response.ok) {
        const payload = await response.json().catch(() => ({}));
        const message = payload.errors?.password?.[0] ?? payload.message;

        throw new Error(
            typeof message === 'string' && message.length > 0
                ? message
                : 'Unable to confirm your password.',
        );
    }
}
