import { LockKeyhole } from 'lucide-react';
import { useState } from 'react';
import type { FormEvent } from 'react';
import InputError from '@/components/input-error';
import PasswordInput from '@/components/password-input';
import { Button } from '@/components/ui/button';
import {
    Dialog,
    DialogContent,
    DialogDescription,
    DialogFooter,
    DialogHeader,
    DialogTitle,
} from '@/components/ui/dialog';
import { Label } from '@/components/ui/label';
import { Spinner } from '@/components/ui/spinner';
import { confirmPassword } from '@/lib/password-confirmation';

type Props = {
    description?: string;
    onConfirmed: () => void;
    onOpenChange: (open: boolean) => void;
    open: boolean;
};

export default function ConfirmPasswordDialog({
    description = 'For your security, please confirm your password to continue.',
    onConfirmed,
    onOpenChange,
    open,
}: Props) {
    const [password, setPassword] = useState('');
    const [error, setError] = useState<string | null>(null);
    const [processing, setProcessing] = useState(false);

    const reset = (): void => {
        setPassword('');
        setError(null);
    };

    const handleSubmit = async (
        event: FormEvent<HTMLFormElement>,
    ): Promise<void> => {
        event.preventDefault();
        setProcessing(true);
        setError(null);

        try {
            await confirmPassword(password);
            reset();
            onOpenChange(false);
            onConfirmed();
        } catch (exception) {
            setError(
                exception instanceof Error
                    ? exception.message
                    : 'Unable to confirm your password.',
            );
        } finally {
            setProcessing(false);
        }
    };

    return (
        <Dialog
            open={open}
            onOpenChange={(nextOpen) => {
                if (!nextOpen) {
                    reset();
                }

                onOpenChange(nextOpen);
            }}
        >
            <DialogContent className="sm:max-w-md">
                <form
                    onSubmit={(event) => void handleSubmit(event)}
                    className="space-y-5"
                >
                    <DialogHeader>
                        <DialogTitle className="flex items-center gap-2">
                            <LockKeyhole className="size-4" />
                            Confirm your password
                        </DialogTitle>
                        <DialogDescription>{description}</DialogDescription>
                    </DialogHeader>

                    <div className="grid gap-2">
                        <Label htmlFor="confirm-password-dialog-password">
                            Password
                        </Label>
                        <PasswordInput
                            id="confirm-password-dialog-password"
                            name="password"
                            value={password}
                            onChange={(event) =>
                                setPassword(event.target.value)
                            }
                            autoComplete="current-password"
                            placeholder="Password"
                            autoFocus
                        />
                        <InputError message={error ?? undefined} />
                    </div>

                    <DialogFooter>
                        <Button
                            type="button"
                            variant="outline"
                            disabled={processing}
                            onClick={() => onOpenChange(false)}
                        >
                            Cancel
                        </Button>
                        <Button
                            type="submit"
                            disabled={processing || password.length === 0}
                            data-test="confirm-password-dialog-button"
                        >
                            {processing && <Spinner />}
                            Confirm
                        </Button>
                    </DialogFooter>
                </form>
            </DialogContent>
        </Dialog>
    );
}
